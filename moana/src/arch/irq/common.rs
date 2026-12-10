// SPDX-License-Identifier: Apache-2.0
//! `GICv2` 和 `GICv3` 共用的寄存器偏移及访问操作。

use moa_mmio::{readl_relaxed, writel_relaxed};
use moa_time::{NSEC_PER_MSEC, Tick, TickRate, TimeNs};

use crate::arch::timer;
use crate::config::KernelConfig;

pub(super) const IGROUPR: usize = 0x080;
pub(super) const ISENABLER: usize = 0x100;
pub(super) const ICENABLER: usize = 0x180;
pub(super) const ISPENDR: usize = 0x200;
pub(super) const IPRIORITYR: usize = 0x400;
pub(super) const ICFGR: usize = 0xc00;

/// 屏蔽写使用的状态寄存器及其完成位。
pub(crate) struct MaskWait {
    pub(super) status: usize,
    pub(super) rwp: u32,
}

impl MaskWait {
    #[inline(always)]
    pub(super) unsafe fn complete(&self, timeout: Tick) {
        // SAFETY: 屏蔽写已发出，状态窗口仍然有效。
        assert!(unsafe { wait_bits(self.status, self.rwp, 0, timeout) }, "GIC RWP timeout");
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
    if !masked && intid >= 16 {
        moa_barrier::system_complete();
    }
    // SAFETY: 调用方已验证当前寄存器窗口和中断号。
    unsafe {
        writel_relaxed(
            base + (if masked { ICENABLER } else { ISENABLER }) + (intid / 32) as usize * 4,
            1 << (intid % 32),
        );
    }
}

#[inline(always)]
pub(super) unsafe fn wait_bits(address: usize, mask: u32, value: u32, timeout: Tick) -> bool {
    // SAFETY: 调用方保证该状态寄存器持续可读。
    unsafe { readl_relaxed(address) & mask == value || poll_bits(address, mask, value, timeout) }
}

#[cold]
#[inline(never)]
unsafe fn poll_bits(address: usize, mask: u32, value: u32, timeout: Tick) -> bool {
    let start = timer::counter();
    loop {
        moa_barrier::cpu_relax();
        // SAFETY: 等待期间调用方保活状态寄存器窗口。
        if unsafe { readl_relaxed(address) } & mask == value {
            return true;
        }
        let elapsed = Tick::from(timer::counter().value().wrapping_sub(start.value()));
        if elapsed >= timeout {
            return false;
        }
    }
}
