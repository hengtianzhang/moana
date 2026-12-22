// SPDX-License-Identifier: Apache-2.0
//! 共享 ITS 的深睡保存与恢复。

use moa_boot::{
    BootIts, GITS_BASER, GITS_BASER_COUNT, GITS_CBASER, GITS_CREADR, GITS_CTLR, GITS_CWRITER,
    GITS_ENABLE, GITS_IMMEDIATE_DISABLE, GITS_QUIESCENT, GITS_TABLE_VALID, PAGE_SIZE,
};
use moa_mmio::{readl_relaxed, readq_relaxed, writel_relaxed, writeq_relaxed};
use moa_time::Tick;

use super::common::wait_bits;
use crate::arch::{self, timer};
use crate::config::KernelConfig;

#[derive(Debug)]
pub(crate) struct ItsState {
    boot: BootIts,
    ctlr: u32,
    cbaser: u64,
    baser: [u64; GITS_BASER_COUNT],
}

impl ItsState {
    #[inline]
    pub(crate) const fn new(boot: &BootIts) -> Self {
        Self { boot: *boot, ctlr: 0, cbaser: 0, baser: [0; GITS_BASER_COUNT] }
    }

    unsafe fn save_disable<C: KernelConfig>(&mut self, timeout: Tick) -> bool {
        let base = arch::phys_to_device::<C>(self.boot.base);
        // SAFETY: 最后一个在线核独占 ITS。
        unsafe {
            self.ctlr = readl_relaxed(base + GITS_CTLR);
            if !disable(base, self.ctlr, timeout) {
                writel_relaxed(base + GITS_CTLR, self.ctlr);
                return false;
            }
            self.cbaser = readq_relaxed(base + GITS_CBASER);
            for (i, value) in self.baser.iter_mut().enumerate() {
                *value = readq_relaxed(base + GITS_BASER + i * size_of::<u64>());
            }
            true
        }
    }

    unsafe fn restore<C: KernelConfig>(&self, timeout: Tick) {
        let base = arch::phys_to_device::<C>(self.boot.base);
        // SAFETY: 当前核独占 ITS，硬件表和队列仍有效。
        unsafe {
            let cbaser = readq_relaxed(base + GITS_CBASER);
            if cbaser & GITS_TABLE_VALID == 0 {
                if !disable(base, readl_relaxed(base + GITS_CTLR), timeout) {
                    arch::__halt();
                }
                // 写 CBASER 将 CREADR 清零。
                writeq_relaxed(base + GITS_CBASER, self.cbaser);
                writeq_relaxed(base + GITS_CWRITER, 0);
                for (i, &value) in self.baser.iter().enumerate() {
                    if value & GITS_TABLE_VALID != 0 {
                        writeq_relaxed(base + GITS_BASER + i * size_of::<u64>(), value);
                    }
                }
                moa_barrier::system_complete();
                if self.boot.restore_bytes != 0 {
                    self.restore_collections(base, timeout);
                }
            } else if cbaser != self.cbaser {
                arch::__halt();
            }
            writel_relaxed(base + GITS_CTLR, self.ctlr);
            moa_barrier::system_complete();
        }
    }

    unsafe fn restore_collections(&self, base: usize, timeout: Tick) {
        // SAFETY: 队列从零开始，队列头部的恢复命令已写回。
        unsafe {
            let bytes = self.boot.restore_bytes;
            let queue_bytes = ((self.cbaser & 0xff) + 1) * PAGE_SIZE;
            if bytes >= queue_bytes {
                arch::__halt();
            }
            let control = self.ctlr | GITS_ENABLE;
            writel_relaxed(base + GITS_CTLR, control);
            if !wait_bits(base + GITS_CTLR, GITS_ENABLE, GITS_ENABLE, timeout) {
                arch::__halt();
            }
            writeq_relaxed(base + GITS_CWRITER, bytes);
            let start = timer::counter();
            loop {
                let read = readq_relaxed(base + GITS_CREADR);
                if read == bytes {
                    break;
                }
                if read & 1 != 0 || timer::counter() - start >= timeout {
                    arch::__halt();
                }
                moa_barrier::cpu_relax();
            }
            // 等待 ITS 静止，确保 Collection 更新生效。
            if !disable(base, control, timeout) {
                arch::__halt();
            }
        }
    }
}

unsafe fn disable(base: usize, control: u32, timeout: Tick) -> bool {
    // SAFETY: 调用方独占该 ITS，寄存器在整个转换期间可访问。
    unsafe {
        let enabled = GITS_ENABLE | GITS_IMMEDIATE_DISABLE;
        writel_relaxed(base + GITS_CTLR, control & !enabled);
        wait_bits(base + GITS_CTLR, GITS_ENABLE | GITS_QUIESCENT, GITS_QUIESCENT, timeout)
    }
}

/// # Safety
/// 仅最后一个在线核可暂停共享 ITS。
pub(super) unsafe fn save_disable<C: KernelConfig>(
    instances: &mut [ItsState],
    timeout: Tick,
) -> bool {
    for (i, instance) in instances.iter_mut().enumerate() {
        // SAFETY: 调用方保证独占共享 ITS。
        if !unsafe { instance.save_disable::<C>(timeout) } {
            // SAFETY: 前序 ITS 已静止并保存现场。
            unsafe { restore::<C>(&instances[..i], timeout) };
            return false;
        }
    }
    true
}

/// # Safety
/// 实例均已静止，当前核独占控制器和保留的表页。
pub(super) unsafe fn restore<C: KernelConfig>(instances: &[ItsState], timeout: Tick) {
    for instance in instances {
        // SAFETY: 调用方保证独占并已保存现场。
        unsafe { instance.restore::<C>(timeout) };
    }
}
