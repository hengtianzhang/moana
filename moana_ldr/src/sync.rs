//! Loader's atomic spinlock.

use core::cell::UnsafeCell;
use core::marker::PhantomData;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicBool, Ordering};

use moa_barrier::cpu_relax;

/// A spinlock for protecting shared values.
#[derive(Debug)]
pub struct Spinlock<T> {
    locked: AtomicBool,
    value: UnsafeCell<T>,
}

impl<T> Spinlock<T> {
    /// Create an unlocked spinlock.
    pub const fn new(value: T) -> Self {
        Self { locked: AtomicBool::new(false), value: UnsafeCell::new(value) }
    }

    /// Acquire the lock, spin-waiting during contention.
    ///
    /// On interrupt or panic paths, if reacquiring the same lock is possible, use
    /// [`Self::try_lock`].
    ///
    /// # Panics
    ///
    /// Triggered when a race condition occurs on targets other than bare-metal `AArch64`.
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

    /// Attempt to acquire the lock once. If acquisition fails, immediately return `None`.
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

// SAFETY: Only the party holding the guard can access the value. Acquire/Release transfers data
// among multiple holders of the lock.
unsafe impl<T: Send> Sync for Spinlock<T> {}

/// A spinlock's exclusive access token, released when exiting scope.
#[derive(Debug)]
#[must_use = "dropping the guard releases the spinlock"]
pub struct SpinlockGuard<'a, T> {
    lock: &'a Spinlock<T>,
    // A shared guard exposes &T, so its Sync requirement must also include T: Sync.
    borrow: PhantomData<&'a mut T>,
}

impl<T> Deref for SpinlockGuard<'_, T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &Self::Target {
        // SAFETY: The guard holds a lock, and during shared borrowing, a mutable borrow of the same
        // guard cannot be obtained.
        unsafe { &*self.lock.value.get() }
    }
}

impl<T> DerefMut for SpinlockGuard<'_, T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut Self::Target {
        // SAFETY: The guard holds the lock. A mutable borrow of the guard guarantees exclusive
        // access to this value.
        unsafe { &mut *self.lock.value.get() }
    }
}

impl<T> Drop for SpinlockGuard<'_, T> {
    #[inline]
    fn drop(&mut self) {
        self.lock.locked.store(false, Ordering::Release);
    }
}
