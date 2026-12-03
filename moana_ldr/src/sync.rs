//! 加载器的原子自旋锁与共用同步类型。

use core::cell::UnsafeCell;
use core::marker::PhantomData;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicBool, Ordering};

use moa_barrier::cpu_relax;
pub use moa_sync::{FakeLock, FakeLockGuard, InitOnce, SeqCount};

/// 保护共享值的自旋锁。
#[derive(Debug)]
pub struct Spinlock<T> {
    locked: AtomicBool,
    value: UnsafeCell<T>,
}

impl<T> Spinlock<T> {
    /// 创建未上锁的自旋锁。
    pub const fn new(value: T) -> Self {
        Self { locked: AtomicBool::new(false), value: UnsafeCell::new(value) }
    }

    /// 获取锁，争用时自旋等待。
    ///
    /// 中断或 panic 路径若可能重入同一把锁，应使用 [`Self::try_lock`]。
    ///
    /// # Panics
    /// 在非 `AArch64` 裸机目标上遇到争用时触发。
    #[inline]
    pub fn lock(&self) -> SpinlockGuard<'_, T> {
        loop {
            if let Some(guard) = self.try_lock() {
                return guard;
            }
            while self.locked.load(Ordering::Relaxed) {
                cpu_relax();
            }
        }
    }

    /// 尝试一次获取锁，获取失败立即返回 `None`。
    #[inline]
    pub fn try_lock(&self) -> Option<SpinlockGuard<'_, T>> {
        if self
            .locked
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
        {
            Some(SpinlockGuard { lock: self, borrow: PhantomData })
        } else {
            None
        }
    }
}

// SAFETY: 只有持有 guard 的一方能访问 value。Acquire/Release 在多个持锁者之间交接数据。
unsafe impl<T: Send> Sync for Spinlock<T> {}

/// 自旋锁的独占访问凭证，离开作用域时释放锁。
#[derive(Debug)]
#[must_use = "dropping the guard releases the spinlock"]
pub struct SpinlockGuard<'a, T> {
    lock: &'a Spinlock<T>,
    // 共享 guard 会暴露 &T，因此其 Sync 条件也须包括 T: Sync。
    borrow: PhantomData<&'a mut T>,
}

impl<T> Deref for SpinlockGuard<'_, T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &Self::Target {
        // SAFETY: guard 持有锁，且共享借用期间无法取得同一 guard 的可变借用。
        unsafe { &*self.lock.value.get() }
    }
}

impl<T> DerefMut for SpinlockGuard<'_, T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut Self::Target {
        // SAFETY: guard 持有锁，对 guard 的可变借用保证此值被独占访问。
        unsafe { &mut *self.lock.value.get() }
    }
}

impl<T> Drop for SpinlockGuard<'_, T> {
    #[inline]
    fn drop(&mut self) {
        self.lock.locked.store(false, Ordering::Release);
    }
}
