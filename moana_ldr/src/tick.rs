//! Virtual counter during the loader's startup phase.

use moa_boot::validate_counter_frequency;
use moa_time::{NSEC_PER_SEC, counter_frequency};

use crate::config::LoaderConfig;

/// Verify the board-type frequency matches `CNTFRQ_EL0` and output the counting period.
pub(crate) fn tick_init<C: LoaderConfig>() {
    let frequency = C::COUNTER_FREQUENCY_HZ;
    let actual = counter_frequency();
    assert!(
        validate_counter_frequency::<C>(actual).is_ok(),
        "configured counter frequency {frequency} differs from CNTFRQ_EL0 {actual}"
    );

    let frequency = u64::from(frequency);
    let period = (NSEC_PER_SEC * 1_000 + frequency / 2) / frequency;
    let nanos = period / 1_000;
    let fraction = period % 1_000;
    if fraction == 0 {
        println!("System counter: {frequency} Hz, {nanos} ns/tick");
    } else {
        println!("System counter: {frequency} Hz, {nanos}.{fraction:03} ns/tick");
    }
}

/// Read the current count value of this core's virtual counter.
pub(crate) fn tick() -> u64 {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            let value: u64;
            // SAFETY: The loader runs at EL1, and entry and firmware are permitted to
            // read the virtual counter.
            unsafe {
                core::arch::asm!(
                    "mrs {value}, cntvct_el0",
                    value = out(reg) value,
                    options(nomem, nostack, preserves_flags),
                );
            }
            value
        },
        _ => unreachable!("the loader counter requires an AArch64 bare-metal softfloat target"),
    }
}
