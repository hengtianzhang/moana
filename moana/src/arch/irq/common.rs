// SPDX-License-Identifier: Apache-2.0
//! Shared register offsets and access operations between `GICv2` and `GICv3`.

use moa_boot::FIRST_PPI;
use moa_mmio::{readl_relaxed, writel_relaxed};
use moa_time::{NSEC_PER_MSEC, Tick, TickRate, TimeNs};

use crate::arch::{__halt, timer};
use crate::config::KernelConfig;

pub(super) const IGROUPR: usize = 0x080;
pub(super) const ISENABLER: usize = 0x100;
pub(super) const ICENABLER: usize = 0x180;
pub(super) const ISPENDR: usize = 0x200;
pub(super) const IPRIORITYR: usize = 0x400;
pub(super) const ICFGR: usize = 0xc00;

#[inline(always)]
pub(super) unsafe fn wait_rwp(status: usize, rwp: u32, timeout: Tick) {
    // SAFETY: The register write has been issued. The status window remains valid
    // during the waiting period.
    if !unsafe { wait_bits(status, rwp, 0, timeout) } {
        __halt();
    }
}

pub(super) const fn wait_timeout<C: KernelConfig>() -> Tick {
    const TIMEOUT: TimeNs = TimeNs::from(NSEC_PER_MSEC);
    const {
        TickRate::new(C::COUNTER_FREQUENCY_HZ)
            .expect("invalid counter frequency")
            .nanos_to_ticks_ceil(TIMEOUT)
            .expect("GIC timeout exceeds counter range")
    }
}

#[inline(always)]
pub(super) unsafe fn set_masked(base: usize, intid: u32, masked: bool) {
    if !masked && intid as usize >= FIRST_PPI {
        moa_barrier::system_complete();
    }
    // SAFETY: The caller has verified the current register window and interrupt number.
    unsafe {
        writel_relaxed(
            base + (if masked { ICENABLER } else { ISENABLER }) + (intid / 32) as usize * 4,
            1 << (intid % 32),
        );
    }
}

#[inline(always)]
pub(super) unsafe fn wait_bits(address: usize, mask: u32, value: u32, timeout: Tick) -> bool {
    // SAFETY: The caller guarantees that this status register remains readable throughout.
    unsafe { readl_relaxed(address) & mask == value || poll_bits(address, mask, value, timeout) }
}

#[cold]
#[inline(never)]
unsafe fn poll_bits(address: usize, mask: u32, value: u32, timeout: Tick) -> bool {
    let start = timer::counter();
    loop {
        moa_barrier::cpu_relax();
        // SAFETY: The caller keeps the status register window mapped throughout the wait.
        if unsafe { readl_relaxed(address) } & mask == value {
            return true;
        }
        let elapsed = Tick::from(timer::counter().value().wrapping_sub(start.value()));
        if elapsed >= timeout {
            return false;
        }
    }
}
