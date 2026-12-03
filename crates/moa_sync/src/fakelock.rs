//! 由调用方提供同步的值容器，不加锁、不屏蔽中断。
//!
//! 可用于用户态或内核：初始化期间串行修改，发布后只读；也可以由外部锁串行化访问。
//! [`FakeLock::fake_lock`] 提供独占访问，[`FakeLock::get`] 提供共享访问。
//! 两者的安全前提由调用方保证，容器本身不实现互斥。

use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};

/// 独占访问 guard；不持有实际锁，析构不执行解锁。
#[must_use = "the exclusive borrow lasts while the guard is held"]
#[derive(Debug)]
pub struct FakeLockGuard<'a, T: ?Sized> {
    data: &'a mut T,
}

impl<T: ?Sized> Deref for FakeLockGuard<'_, T> {
    type Target = T;

    #[inline(always)]
    fn deref(&self) -> &T {
        self.data
    }
}

impl<T: ?Sized> DerefMut for FakeLockGuard<'_, T> {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut T {
        self.data
    }
}

/// 与内部值具有相同的内存布局。访问约束见模块文档。
#[repr(transparent)]
#[derive(Debug)]
pub struct FakeLock<T: ?Sized> {
    data: UnsafeCell<T>,
}

// SAFETY: 移动容器会转移 T 的所有权。
unsafe impl<T: ?Sized + Send> Send for FakeLock<T> {}

// SAFETY: T 可以跨线程转移、共享；访问时的互斥与发布由 unsafe 方法的调用方保证。
unsafe impl<T: ?Sized + Send + Sync> Sync for FakeLock<T> {}

impl<T> FakeLock<T> {
    /// 构造容器。
    pub const fn new(t: T) -> Self {
        Self { data: UnsafeCell::new(t) }
    }
}

impl<T: ?Sized> FakeLock<T> {
    /// 取得独占访问；不阻塞、不屏蔽中断。
    ///
    /// # Safety
    /// 从调用开始到 guard 及其派生借用结束，必须保证没有其他访问或仍存活的数据引用。
    /// 跨线程访问还必须由外部同步建立 happens-before 关系。
    #[inline(always)]
    pub const unsafe fn fake_lock(&self) -> FakeLockGuard<'_, T> {
        // SAFETY: 调用方保证借用期间独占数据。
        FakeLockGuard { data: unsafe { &mut *self.data.get() } }
    }

    /// 取得共享引用，适用于已发布且不再修改的数据。
    ///
    /// # Safety
    /// 此前写入必须 happens-before 本次读取；在返回引用存活期间不得有独占访问。
    #[inline(always)]
    pub const unsafe fn get(&self) -> &T {
        // SAFETY: 调用方保证已发布且借用期间无独占访问。
        unsafe { &*self.data.get() }
    }

    /// 消费 guard，结束独占借用；没有实际解锁动作。
    #[inline(always)]
    pub const fn fake_unlock(_guard: FakeLockGuard<'_, T>) {}
}
