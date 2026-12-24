//! A value container with caller-provided synchronization. It neither locks nor masks interrupts.
//!
//! Usable in user space or kernel: serially modified during initialization, read-only after
//! publication. Alternatively, accessible through external locking for serial access.
//! [`FakeLock::fake_lock`] provides exclusive access, [`FakeLock::get`] provides shared access.
//! Both have security assumptions guaranteed by the caller. The container itself
//! does not implement mutexes.

use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};

/// Exclusive access guard. Does not hold the actual lock, and unlock is not
/// performed on destruction.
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

/// Has the same memory layout as the internal value. Access constraints are described in
/// the module documentation.
#[repr(transparent)]
#[derive(Debug)]
pub struct FakeLock<T: ?Sized> {
    data: UnsafeCell<T>,
}

// SAFETY: T can be transferred and shared across threads. Mutual exclusion and publication are
// guaranteed by the caller of the unsafe method.
unsafe impl<T: ?Sized + Send + Sync> Sync for FakeLock<T> {}

impl<T> FakeLock<T> {
    /// Construct a container.
    pub const fn new(t: T) -> Self {
        Self { data: UnsafeCell::new(t) }
    }
}

impl<T: ?Sized> FakeLock<T> {
    /// Acquire exclusive access. Non-blocking, interrupts not masked.
    ///
    /// # Safety
    ///
    /// From the start of the call until the guard and its derived borrows are dropped, it must be
    /// guaranteed that no other access or live data references exist. Cross-thread access also
    /// requires an external synchronization mechanism to establish a happens-before relationship.
    #[inline(always)]
    pub const unsafe fn fake_lock(&self) -> FakeLockGuard<'_, T> {
        // SAFETY: The caller guarantees exclusive access to the data during the borrow period.
        FakeLockGuard { data: unsafe { &mut *self.data.get() } }
    }

    /// Acquire a shared reference suitable for data that has been published and is
    /// no longer being modified.
    ///
    /// # Safety
    ///
    /// The previous write must happen-before the current read. No exclusive access is permitted
    /// during the lifetime of the returned reference.
    #[inline(always)]
    pub const unsafe fn get(&self) -> &T {
        // SAFETY: The caller guarantees the value is published and there is no exclusive access
        // during the borrow period.
        unsafe { &*self.data.get() }
    }
}
