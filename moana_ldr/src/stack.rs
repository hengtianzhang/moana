//! Private boot stack for each loader core.

use moa_boot::LOADER_STACK_SIZE;

/// One stack slot of the startup stack array.
#[doc(hidden)]
#[derive(Debug)]
#[repr(C, align(16))]
pub struct __BootStack {
    _bytes: [u8; LOADER_STACK_SIZE],
}

impl __BootStack {
    /// Stack slot zero-initialized.
    pub const ZERO: Self = Self { _bytes: [0; LOADER_STACK_SIZE] };
}
