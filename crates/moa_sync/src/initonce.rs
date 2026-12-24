//! Values written during initialization and made read-only after publication, suitable for user
//! space and kernel space.
//!
//! Reading is a regular load, without state checking or atomic execution. The caller is responsible
//! for serial initialization and publication. Reads overlapping with initialization, or invalid
//! aliasing, remain undefined behavior.
//! The state bit is for write and drop ownership management only, does not participate in read
//! paths, and does not indicate cross-thread publication.

use core::cell::{Cell, UnsafeCell};
use core::mem::MaybeUninit;

/// Initialization storage for external synchronization. Instances that are not initialized can be
/// safely destructed. Initialized values are released during destruction.
///
/// `repr(C)` ensures the value is at offset 0. The kernel boot assembly directly reads the first
/// field of scalar instances.
#[derive(Debug)]
#[repr(C)]
pub struct InitOnce<T> {
    value: UnsafeCell<MaybeUninit<T>>,
    initialized: Cell<bool>,
}

// SAFETY: T can be transferred and shared across threads. The unsafe access guarantee ensures
// serial writes, publication, and reference validity.
unsafe impl<T: Send + Sync> Sync for InitOnce<T> {}

impl<T> InitOnce<T> {
    /// Construct with valid initial value. During initialization, set releases
    /// the replaced initial value.
    pub const fn new(initial: T) -> Self {
        Self { value: UnsafeCell::new(MaybeUninit::new(initial)), initialized: Cell::new(true) }
    }

    /// Construct uninitialized storage. Must be set before read.
    pub const fn uninit() -> Self {
        Self { value: UnsafeCell::new(MaybeUninit::uninit()), initialized: Cell::new(false) }
    }

    /// Written during serial initialization, releases the previously initialized value.
    ///
    /// # Safety
    ///
    /// No concurrent access or live references to old values are allowed. All old borrows must be
    /// dropped and readers must be excluded before a subsequent write.
    /// Cross-thread reads must occur via external synchronization after initialization is complete.
    #[inline(always)]
    pub unsafe fn set(&self, v: T) {
        // SAFETY: The caller guarantees exclusive access. The old content of MaybeUninit may not
        // have been initialized yet.
        let mut old = unsafe { self.value.get().replace(MaybeUninit::new(v)) };
        if self.initialized.replace(true) {
            // SAFETY: The old value is valid when the state bit is true. The new value is stored
            // first. Even if the old value's destructor panics, its validity is not affected.
            unsafe { old.assume_init_drop() };
        }
    }

    /// Get a read-only reference. No state checking, no synchronization.
    ///
    /// # Safety
    ///
    /// The value must already be initialized, with a prior write happening-before the current read.
    /// No writes must occur on the returned reference during its lifetime.
    #[inline(always)]
    pub unsafe fn get_ref(&self) -> &T {
        // SAFETY: The caller guarantees that the value is initialized, published, and not modified
        // during the borrow period.
        unsafe { (*self.value.get()).assume_init_ref() }
    }
}

impl<T> Drop for InitOnce<T> {
    fn drop(&mut self) {
        if *self.initialized.get_mut() {
            // SAFETY: Exclusive self and the status bit is true, exactly
            // one valid value in the slot.
            unsafe { self.value.get_mut().assume_init_drop() };
        }
    }
}
