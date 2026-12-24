// SPDX-License-Identifier: Apache-2.0
//! Deep-sleep save and restore for shared ITS.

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
        // SAFETY: Last online ARM kernel exclusive ITS.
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
        // SAFETY: Current core exclusively owns ITS. Hardware tables and queues remain valid.
        unsafe {
            let cbaser = readq_relaxed(base + GITS_CBASER);
            if cbaser & GITS_TABLE_VALID == 0 {
                if !disable(base, readl_relaxed(base + GITS_CTLR), timeout) {
                    arch::__halt();
                }
                // Write CBASER to clear CREADR.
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
        // SAFETY: The queue starts from zero, and the recovery command at the head of the queue has
        // been written back.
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
            // Wait for ITS to stall, ensuring Collection updates take effect.
            if !disable(base, control, timeout) {
                arch::__halt();
            }
        }
    }
}

unsafe fn disable(base: usize, control: u32, timeout: Tick) -> bool {
    // SAFETY: The caller exclusively owns the ITS. The register remains accessible
    // throughout the transition.
    unsafe {
        let enabled = GITS_ENABLE | GITS_IMMEDIATE_DISABLE;
        writel_relaxed(base + GITS_CTLR, control & !enabled);
        wait_bits(base + GITS_CTLR, GITS_ENABLE | GITS_QUIESCENT, GITS_QUIESCENT, timeout)
    }
}

/// # Safety
///
/// Only the last online ARM core can suspend the shared ITS.
pub(super) unsafe fn save_disable<C: KernelConfig>(
    instances: &mut [ItsState],
    timeout: Tick,
) -> bool {
    for (i, instance) in instances.iter_mut().enumerate() {
        // SAFETY: The caller guarantees exclusive access to the shared ITS.
        if !unsafe { instance.save_disable::<C>(timeout) } {
            // SAFETY: Pre-order: ITS is already halted and context is saved.
            unsafe { restore::<C>(&instances[..i], timeout) };
            return false;
        }
    }
    true
}

/// # Safety
///
/// All instances are halted. The current core exclusively holds the controller
/// and retains the table pages.
pub(super) unsafe fn restore<C: KernelConfig>(instances: &[ItsState], timeout: Tick) {
    for instance in instances {
        // SAFETY: The caller guarantees exclusive access and has already saved the context.
        unsafe { instance.restore::<C>(timeout) };
    }
}
