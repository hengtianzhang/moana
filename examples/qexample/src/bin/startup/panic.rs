//! Handle a panic with a custom `#[moana_std::panic]` callback.
//!
//! The callback prints the panic message and source location, then shuts down QEMU.

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::panic::PanicInfo;
use core::sync::atomic::{AtomicBool, Ordering};

use moana_std::boot::InitialCap;
use moana_std::cap::{self, Cap};
use moana_std::moa::barrier::cpu_relax;

static DEMO_PANIC: AtomicBool = AtomicBool::new(false);

#[moana_std::main]
fn main() {
    if qruntime::cpuid() == 0 {
        // After entering main, if a panic occurs, the UART has already
        // completed its initialization.
        qruntime::println!("CPU0: Trigger an intentional panic in main");
        DEMO_PANIC.store(true, Ordering::Relaxed);
        panic!("example panic");
    }
}

#[moana_std::panic]
fn on_panic(info: &PanicInfo<'_>) -> ! {
    // The serial runtime is used only for panics actively triggered after entering main.
    if DEMO_PANIC.swap(false, Ordering::Relaxed) {
        qruntime::println!("  Custom handler received: {}", info.message());
        if let Some(location) = info.location() {
            qruntime::println!("  Panic location: {location}");
        }
        qruntime::flush();
        // SAFETY: CPU0's root task holds the startup power capability, and the output
        // has been written to UART.
        let _ = unsafe { cap::system_off(Cap::from(InitialCap::PowerControl.value())) };
    }
    loop {
        cpu_relax();
    }
}
