//! Measure how long `WFE` waits on a core with a timer event stream.
//!
//! If the core advertises `HwCap::Evtstrm`, report the longest of eight waits. Interrupts and other
//! events can also end a wait. QEMU TCG timings describe the emulator only.

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::boot::HwCap;
use moana_std::moa::time::Tick;
use qsupport::{boot_info, counter, tick_rate};

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        let cpu = qruntime::cpuid();
        // SAFETY: The root task entry in this example receives the boot
        // block delivered by the kernel.
        if !unsafe { boot_info() }.has_hwcap(HwCap::Evtstrm) {
            qruntime::println!("CPU{cpu}: Timer event stream is unavailable");
            return;
        }
        let rate = tick_rate();
        let mut longest = Tick::ZERO;
        for _ in 0..8 {
            // SAFETY: This core has advertised an event stream, allowing EL0 to execute WFE.
            longest = longest.max(unsafe { sample_wait() });
        }
        let nanos = rate.saturating_ticks_to_nanos_floor(longest).value();
        qruntime::println!("CPU{cpu}: Event stream enabled, longest of 8 WFE samples {nanos} ns");
    });
}

unsafe fn sample_wait() -> Tick {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            // SAFETY: The caller has validated the event stream. First clear existing wait flags
            // using local events.
            unsafe {
                core::arch::asm!("sevl", "wfe", options(nostack, preserves_flags));
            }
            let start = counter();
            // SAFETY: This core supports WFE, subsequent events or interrupts can end the wait.
            unsafe {
                core::arch::asm!("wfe", options(nostack, preserves_flags));
            }
            counter() - start
        },
        _ => {
            let _ = counter;
            unreachable!()
        },
    }
}
