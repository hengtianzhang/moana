//! Read the virtual counter of `AArch64` from user space.

use moana_std::moa::time::{Tick, TickRate};

/// Read the virtual counter.
pub fn counter() -> Tick {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            let value: u64;
            // SAFETY: Moana allows user space to read virtual counters.
            unsafe {
                core::arch::asm!("mrs {value}, cntvct_el0", value = out(reg) value,
                    options(nostack, preserves_flags));
            }
            Tick::from(value)
        },
        _ => {
            unreachable!()
        },
    }
}

/// Read the counter frequency and construct the conversion ratio.
///
/// # Panics
///
/// The goal is not the `AArch64` bare metal user space, or triggering when the
/// counter frequency is zero.
pub fn tick_rate() -> TickRate {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            let hz = moana_std::moa::time::counter_frequency();
            TickRate::new(hz).expect("counter frequency")
        },
        _ => unreachable!(),
    }
}
