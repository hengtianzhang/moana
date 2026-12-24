//! Initialize TLS, executing construction, user entry, destruction, and exit handling in sequence.

use super::termination::ExitCode;
use crate::boot;
use crate::tls::{TlsImage, TlsLayout};

unsafe extern "Rust" {
    fn __moana_user_main() -> ExitCode;

    fn __moana_user_exit(code: i32) -> !;
}

/// Compute the TLS base address below the initial SP in entry assembly, without reading the initial
/// TP. After rounding down to image alignment, the address also satisfies the SP's 16-byte
/// alignment requirement.
#[doc(hidden)]
#[inline(always)]
pub extern "C" fn __tls_base(sp: usize) -> usize {
    let layout = TlsLayout::current();
    moa_align::align_down(sp - layout.size, layout.align)
}

/// Initialize the TLS for the first thread in entry assembly, returning the TP to be installed.
/// This function only initializes memory, does not modify the current thread pointer, and does not
/// access thread-local variables.
///
/// # Safety
///
/// The area must be at the address returned by [`__tls_base`], and the entry assembly must have
/// adjusted SP to this location.
/// Sufficient writable space must be available below the initial SP to accommodate the TLS region,
/// alignment padding, and runtime stack frame.
/// The region must be separate from the execution stack and template, and must remain valid until
/// the thread stops accessing TLS.
#[doc(hidden)]
#[inline(always)]
pub unsafe extern "C" fn __prepare_tls(area: usize) -> *mut u8 {
    let image = TlsImage::current();
    // SAFETY: The caller guarantees that the entry assembly reserves a complete region that does
    // not overlap with the execution stack or template.
    unsafe { image.init(area as *mut u8) }
}

type ArrayFn = unsafe extern "C" fn();

unsafe extern "C" {
    // Both tables have exclusive boundaries at the ends. The start and end addresses of
    // an empty table are equal.
    static __init_array_start: ArrayFn;
    static __init_array_end: ArrayFn;
    static __fini_array_start: ArrayFn;
    static __fini_array_end: ArrayFn;
}

/// Execute the construction table in forward order, or the destruction table in reverse order.
///
/// # Safety
///
/// Image and TLS must be ready. Upon execution of the destructor table, the user entry point must
/// have returned normally.
#[inline(always)]
unsafe fn run_array<const REVERSE: bool>() {
    let (mut start, mut end) = if REVERSE {
        (&raw const __fini_array_start, &raw const __fini_array_end)
    } else {
        (&raw const __init_array_start, &raw const __init_array_end)
    };
    while start < end {
        // SAFETY: Both cursors in a non-empty interval are within the table or at exclusive ends.
        // The retrieved table entry is valid and callable.
        unsafe {
            let slot = if REVERSE {
                end = end.sub(1);
                end
            } else {
                let slot = start;
                start = start.add(1);
                slot
            };
            slot.read()();
        }
    }
}

/// Run construction, user entry, destruction, and exit handlers after TLS is installed. Each
/// program instance enters once. Ordinary threads do not re-execute global
/// constructors and destructors.
///
/// # Safety
///
/// The entry assembly must have installed the full TLS for this thread, and the startup state must
/// satisfy the contract of [`main`](macro@crate::main).
/// From entry into this function, the thread must maintain TP unchanged.
#[doc(hidden)]
pub unsafe extern "C" fn __start(argument: usize) -> ! {
    boot::set_bootarg(argument);
    // SAFETY: The construction table has been sorted by the linker, and
    // the image and TLS are ready.
    unsafe { run_array::<false>() };
    // SAFETY: The main macro generates a correctly signed entry wrapper, and runtime
    // initialization is complete.
    let code = unsafe { __moana_user_main() }.value();
    // SAFETY: User entry returned normally. The destructor table and TLS
    // within the image remain valid.
    unsafe { run_array::<true>() };
    // SAFETY: Strong symbols exported by the macro or default weak symbols below follow this ABI
    // and do not return.
    unsafe { __moana_user_exit(code) }
}

/// The default exit handler panics with the exit code. A user image can override it at link time
/// with the exit attribute macro.
#[linkage = "weak"]
#[unsafe(export_name = "__moana_user_exit")]
fn default_exit(code: i32) -> ! {
    core::panic!("user main returned with code {code} without an exit handler")
}
