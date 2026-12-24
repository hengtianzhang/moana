// SPDX-License-Identifier: Apache-2.0
//! Hardware frequency of the generic counter.

/// Read the `CNTFRQ_EL0` of this core, unit is Hz.
///
/// # Panics
///
/// Triggered when called on targets other than bare-metal `AArch64`.
#[inline(always)]
pub fn counter_frequency() -> u32 {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            let hz: u32;
            // SAFETY: CNTFRQ_EL0 can be read from EL1. Moana also exposes
            // general-purpose counters to EL0.
            unsafe {
                core::arch::asm!(
                    "mrs {hz:x}, cntfrq_el0",
                    hz = out(reg) hz,
                    options(nomem, nostack, preserves_flags),
                );
            }
            hz
        },
        _ => unreachable!(),
    }
}
