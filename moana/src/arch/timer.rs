// SPDX-License-Identifier: Apache-2.0
//! This core's virtual timer.

use moa_boot::{KernelBootStatus, Result};
use moa_time::Tick;

use crate::arch::regs;
use crate::config::KernelConfig;

const EVENT_STREAM_HZ: u32 = 10_000;

const SCTLR_N_TWE: u64 = 1 << 18;

const fn event_trigger_bit<C: KernelConfig>() -> u32 {
    let divider = C::COUNTER_FREQUENCY_HZ / (2 * EVENT_STREAM_HZ);
    let bit = moa_align::floor_log2(divider);
    if bit > 0 && divider & (1 << (bit - 1)) != 0 { bit + 1 } else { bit }
}

/// Configure this core's user counter access. When the event stream is enabled,
/// also enable user space `WFE`.
#[moa_sec_macros::init]
pub(crate) fn check_user_counter<C: KernelConfig>() -> Result<()> {
    const USER_COUNTERS: u64 = 0b11;
    const EVENT_ENABLE: u64 = 1 << 2;
    const EVENT_DIRECTION: u64 = 1 << 3;
    const EVENT_SHIFT: u32 = 4;
    const EVENT_MAX: u32 = 15;
    const EVENT_SCALE: u64 = 1 << 17;
    const EVENT_MASK: u64 =
        EVENT_ENABLE | EVENT_DIRECTION | (EVENT_MAX as u64) << EVENT_SHIFT | EVENT_SCALE;
    const ECV_SHIFT: u32 = 60;

    let mismatch = Err(KernelBootStatus::CPU_CAP_MISMATCH);
    let events = if const { C::CPU_CAP.has_evtstrm } {
        let bit = const { event_trigger_bit::<C>() };
        if bit <= EVENT_MAX {
            EVENT_ENABLE | u64::from(bit) << EVENT_SHIFT
        } else if matches!(regs::id_aa64mmfr0_el1() >> ECV_SHIFT, 1 | 2) {
            EVENT_ENABLE | EVENT_SCALE | u64::from(bit - 8) << EVENT_SHIFT
        } else {
            return mismatch;
        }
    } else {
        0
    };
    let control = (regs::cntkctl_el1() & !EVENT_MASK) | USER_COUNTERS | events;
    write_user_counter::<C>(control);
    // The base event stream lacks a dedicated ID field. Reading the control bits confirms that this
    // core has accepted the configuration.
    if C::CPU_CAP.has_evtstrm
        && (regs::cntkctl_el1() & EVENT_MASK != events || regs::sctlr_el1() & SCTLR_N_TWE == 0)
    {
        return mismatch;
    }
    Ok(())
}

#[inline(always)]
fn write_user_counter<C: KernelConfig>(control: u64) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: Boot at EL1 masks exceptions, no user thread is running on this core.
            unsafe {
                core::arch::asm!("msr cntkctl_el1, {}", in(reg) control,
                    options(nostack, preserves_flags));
                if const { C::CPU_CAP.has_evtstrm } {
                    core::arch::asm!("msr sctlr_el1, {}", in(reg) regs::sctlr_el1() | SCTLR_N_TWE,
                        options(nostack, preserves_flags));
                }
                core::arch::asm!("isb", options(nostack, preserves_flags));
            }
        },
        _ => {
            let _ = (control, C::CPU_CAP.has_evtstrm);
            unreachable!()
        },
    }
}

/// Current virtual counter read value.
#[inline]
pub(crate) fn counter() -> Tick {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            let value: u64;
            // SAFETY: The kernel reads this core's virtual counter in EL1.
            unsafe {
                core::arch::asm!(
                    "mrs {}, cntvct_el0",
                    out(reg) value,
                    options(nomem, nostack, preserves_flags),
                );
            }
            Tick::from(value)
        },
        _ => unreachable!(),
    }
}

/// Recent write to this core's comparator indicates that `Tick::MAX`
/// signifies the timer is disabled.
#[derive(Debug)]
#[repr(transparent)]
pub(crate) struct Timer(Tick);

impl Timer {
    pub(crate) const fn new() -> Self {
        Self(Tick::MAX)
    }

    /// This core has already loaded the deadline. It is used only to determine budget expiry when
    /// the scheduling state has not been modified.
    #[inline(always)]
    pub(crate) const fn deadline(&self) -> Tick {
        self.0
    }

    /// Reset the timer to a disabled state for startup or after firmware return.
    ///
    /// # Safety
    ///
    /// The caller must mask exceptions and have exclusive access to the local virtual timer.
    pub(super) unsafe fn reset(&mut self) {
        *self = Self::new();
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                // SAFETY: The caller holds exclusive access to CNTV. The barrier ensures that the
                // close operation takes effect before further scheduling continues.
                unsafe {
                    core::arch::asm!(
                        "msr cntv_ctl_el0, xzr",
                        "isb",
                        options(nostack, preserves_flags)
                    );
                }
            },
            _ => unreachable!(),
        }
    }

    /// Install an absolute deadline. Disable the timer when `Tick::MAX` is provided.
    ///
    /// # Safety
    ///
    /// The caller must mask exceptions and have exclusive access to the local virtual timer.
    /// Software state must match the hardware.
    #[inline(always)]
    pub(super) unsafe fn update(&mut self, deadline: Tick) {
        let previous = self.0;
        if previous == deadline {
            return;
        }
        if deadline == Tick::MAX {
            // SAFETY: Caller exclusively owns CNTV.
            unsafe { self.reset() };
            return;
        }
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                // SAFETY: First update the comparison value. Enable the timer only if it was
                // previously disabled.
                unsafe {
                    core::arch::asm!(
                        "msr cntv_cval_el0, {deadline}",
                        deadline = in(reg) deadline.value(),
                        options(nostack, preserves_flags),
                    );
                    if previous == Tick::MAX {
                        core::arch::asm!(
                            "msr cntv_ctl_el0, {enable}",
                            enable = in(reg) 1u64,
                            options(nostack, preserves_flags),
                        );
                    }
                    core::arch::asm!("isb", options(nostack, preserves_flags));
                }
                self.0 = deadline;
            },
            _ => unreachable!(),
        }
    }
}

#[cfg(test)]
mod tests {
    mod config {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/board.rs"));
    }

    use config::TestBoard;

    use super::event_trigger_bit;

    #[test]
    fn event_stream_uses_the_nearest_power_of_two_period() {
        assert_eq!(const { event_trigger_bit::<TestBoard<24_000_000>>() }, 10);
        assert_eq!(const { event_trigger_bit::<TestBoard<62_500_000>>() }, 12);
        assert_eq!(const { event_trigger_bit::<TestBoard<30_720_000>>() }, 11);
        assert_eq!(const { event_trigger_bit::<TestBoard<1>>() }, 0);
        assert_eq!(const { event_trigger_bit::<TestBoard<{ u32::MAX }>>() }, 18);
    }
}
