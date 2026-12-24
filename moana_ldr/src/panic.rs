//! Rust panic handling in the loader.

use core::panic::PanicInfo;

use crate::arch::{__boot_panic, disable_exceptions};
use crate::config::LoaderConfig;
use crate::print::{PRINT_LOCK, print_unlocked};

/// Output panic information for the current board type, then halt. Acquire console lock and hold it
/// until shutdown. When a holding core panics, it will spin at the lock acquisition site.
///
/// # Safety
///
/// `C` must match the board type of this loader image, the serial port must be initialized, and the
/// Device mapping must remain valid.
#[doc(hidden)]
#[cold]
pub unsafe fn __panic<C: LoaderConfig>(info: &PanicInfo<'_>) -> ! {
    disable_exceptions();
    let _guard = PRINT_LOCK.lock();
    // SAFETY: Caller guarantees board type and UART are valid, current core holds console lock.
    unsafe {
        print_unlocked::<C>(&format_args!(
            "\n========== MOANA LOADER PANIC ==========\n\
             {info}\n\
             ========================================\n"
        ));
    }
    // SAFETY: On bare-metal target calling from EL1, the stop-and-wait entry will mask exceptions.
    unsafe { __boot_panic() }
}
