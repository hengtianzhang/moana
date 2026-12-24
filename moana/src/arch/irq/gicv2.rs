// SPDX-License-Identifier: Apache-2.0
//! Kernel's `GICv2` MMIO operations.

use core::array;
use core::marker::PhantomData;

use moa_boot::{FIRST_PPI, GicV2Config};
use moa_mmio::{readl_relaxed, writeb_relaxed, writel_relaxed};
use moa_time::Tick;
use moa_uapi::IpiNumber;

use super::common::{self, ICENABLER, IPRIORITYR};
use super::dispatch::{IrqAck, Irqchip};
use super::power::{self, IrqchipPower, LocalBank, SpiBank};
use crate::arch;
use crate::config::KernelConfig;

const GICD_ITARGETSR: usize = 0x800;
const GICD_SGIR: usize = 0xf00;
const GICD_SPENDSGIR: usize = 0xf20;

const GICC_CTLR: usize = 0x000;
const GICC_PMR: usize = 0x004;
const GICC_BPR: usize = 0x008;
const GICC_IAR: usize = 0x00c;
const GICC_EOIR: usize = 0x010;
const GICC_HPPIR: usize = 0x018;
const GICC_DIR: usize = 0x1000;

const GICC_ENABLE_GROUPS: u32 = 0b11;
const GICC_INTID_MASK: u32 = 0x3ff;

const SGIR_TARGET_SHIFT: u32 = 16;

pub(super) struct LocalSnapshot {
    bank: LocalBank,
    sgi_sources: [u32; FIRST_PPI / size_of::<u32>()],
    control: u32,
    mask: u32,
    binary_point: u32,
}

pub(super) struct GicV2<C>(PhantomData<C>);

impl<C: KernelConfig> Irqchip for GicV2<C> {
    type Config = GicV2Config;
    type IpiTarget = u8;

    const MASKS_SGI_BY_PRIORITY: bool = true;

    #[inline(always)]
    unsafe fn acknowledge(config: &Self::Config) -> IrqAck {
        // SAFETY: Boot code mapped this core's CPU interface. Local IRQs are masked on entry.
        let token = unsafe { readl_relaxed(cpu_interface::<C>(config) + GICC_IAR) };
        IrqAck { intid: token & GICC_INTID_MASK, token }
    }

    #[inline(always)]
    unsafe fn handoff(config: &Self::Config, ack: IrqAck) {
        // SAFETY: The token comes from this acknowledgement. With EOImode=1
        // this only drops priority.
        unsafe { writel_relaxed(cpu_interface::<C>(config) + GICC_EOIR, ack.token) };
    }

    #[inline(always)]
    unsafe fn end(config: &Self::Config, token: u32) {
        // SAFETY: The token identifies an active local interrupt whose priority
        // has already been dropped.
        unsafe { writel_relaxed(cpu_interface::<C>(config) + GICC_DIR, token) };
    }

    #[inline(always)]
    unsafe fn pending(config: &Self::Config) -> u32 {
        // SAFETY: Boot code mapped the local CPU interface.
        (unsafe { readl_relaxed(cpu_interface::<C>(config) + GICC_HPPIR) }) & GICC_INTID_MASK
    }

    #[inline(always)]
    unsafe fn mask(config: &Self::Config, _: usize, intid: u32, _: Tick) {
        let base = Self::distributor(config);
        // SAFETY: The banked distributor register is valid for this core, and the interrupt number
        // has been verified.
        unsafe {
            if (intid as usize) < FIRST_PPI {
                writeb_relaxed(
                    base + IPRIORITYR + intid as usize,
                    GicV2Config::MASKED_SGI_PRIORITY,
                );
            } else {
                common::set_masked(base, intid, true);
            }
        }
        moa_barrier::system_complete();
    }

    #[inline(always)]
    unsafe fn unmask(config: &Self::Config, _: usize, intid: u32) {
        let base = Self::distributor(config);
        // SAFETY: The banked distributor register is valid for this core, and the interrupt number
        // has been verified.
        unsafe {
            if (intid as usize) < FIRST_PPI {
                writeb_relaxed(base + IPRIORITYR + intid as usize, GicV2Config::DEFAULT_PRIORITY);
            } else {
                common::set_masked(base, intid, false);
            }
        }
        moa_barrier::system_complete();
    }

    #[inline(always)]
    fn encode_ipi<'a>(
        number: IpiNumber,
        mut targets: impl Iterator<Item = &'a Self::IpiTarget>,
        operands: &mut [u64],
    ) -> usize {
        let Some(&first) = targets.next() else { return 0 };
        let mask = targets.fold(first, |mask, &target| mask | target);
        operands[0] = (u64::from(mask) << SGIR_TARGET_SHIFT) | number.value();
        1
    }

    #[inline(always)]
    unsafe fn send_ipi(config: &Self::Config, operands: &[u64], _: bool) {
        let encoded_sgi = operands[0];
        moa_barrier::inner_store_complete();
        // SAFETY: The encoding includes SGI number and hardware target mask.
        unsafe { writel_relaxed(Self::distributor(config) + GICD_SGIR, encoded_sgi.truncate()) };
        moa_barrier::system_complete();
    }
}

impl<C: KernelConfig> IrqchipPower for GicV2<C> {
    type LocalSnapshot = LocalSnapshot;
    type SpiRoutes = [u32; 8];

    const DISTRIBUTOR_RWP: u32 = 0;
    const DISTRIBUTOR_GROUPS: u32 = 0b11;

    #[inline(always)]
    fn distributor(config: &Self::Config) -> usize {
        arch::phys_to_device::<C>(config.distributor())
    }

    unsafe fn mask_local(config: &Self::Config, _: usize, mask: u32, _: Tick) {
        let base = Self::distributor(config);
        let sgi_mask = (1 << FIRST_PPI) - 1;
        let mut sgi = mask & sgi_mask;
        let ppi = mask & !sgi_mask;
        // SAFETY: This core has exclusive access to the banked SGI and PPI registers.
        unsafe {
            while sgi != 0 {
                let intid = sgi.trailing_zeros() as usize;
                writeb_relaxed(base + IPRIORITYR + intid, GicV2Config::MASKED_SGI_PRIORITY);
                sgi &= sgi - 1;
            }
            if ppi != 0 {
                writel_relaxed(base + ICENABLER, ppi);
            }
        }
    }

    unsafe fn save_local(config: &Self::Config, _: usize) -> Self::LocalSnapshot {
        let local = Self::distributor(config);
        let interface = cpu_interface::<C>(config);
        // SAFETY: This core has exclusive access to its local interrupt interface.
        unsafe {
            let control = readl_relaxed(interface + GICC_CTLR);
            let mask = readl_relaxed(interface + GICC_PMR);
            let binary_point = readl_relaxed(interface + GICC_BPR);
            let bank = LocalBank::save(local);
            let sgi_sources =
                array::from_fn(|word| readl_relaxed(local + GICD_SPENDSGIR + word * 4));
            LocalSnapshot { bank, sgi_sources, control, mask, binary_point }
        }
    }

    unsafe fn quiesce_local(
        config: &Self::Config,
        _: usize,
        saved: &Self::LocalSnapshot,
        _: Tick,
    ) -> bool {
        // SAFETY: This core saved its interface configuration and masked IRQs.
        unsafe {
            writel_relaxed(
                cpu_interface::<C>(config) + GICC_CTLR,
                saved.control & !GICC_ENABLE_GROUPS,
            );
        };
        moa_barrier::system_complete();
        true
    }

    unsafe fn restore_local(config: &Self::Config, _: usize, saved: &Self::LocalSnapshot, _: Tick) {
        let local = Self::distributor(config);
        // SAFETY: This core has exclusive access to the interface. Restore banked interrupts before
        // enabling the CPU interface.
        unsafe {
            saved.bank.restore(local, |pending| {
                for (word, &sources) in saved.sgi_sources.iter().enumerate() {
                    let base = local + GICD_SPENDSGIR + word * size_of::<u32>();
                    // Replay only SGIs with a source. QEMU marks even writes
                    // of a zero byte as pending.
                    for (offset, mask) in sources.to_le_bytes().into_iter().enumerate() {
                        if mask != 0 {
                            writeb_relaxed(base + offset, mask);
                        }
                    }
                }
                let ppis = pending & 0xffff_0000;
                if ppis != 0 {
                    writel_relaxed(local + common::ISPENDR, ppis);
                }
            });
            let interface = cpu_interface::<C>(config);
            writel_relaxed(interface + GICC_PMR, saved.mask);
            writel_relaxed(interface + GICC_BPR, saved.binary_point);
            writel_relaxed(interface + GICC_CTLR, saved.control);
        }
        moa_barrier::system_complete();
    }

    #[moa_sec_macros::init]
    unsafe fn save_distributor_config(
        config: &Self::Config,
        irq_count: usize,
        banks: &mut [SpiBank<Self::SpiRoutes>],
    ) {
        let base = Self::distributor(config);
        // SAFETY: This core has exclusive access to the distributor. Each routing
        // register covers four SPIs.
        unsafe {
            power::save_distributor_config(base, irq_count, banks, |irq, count, routes| {
                for (word, route) in routes[..count / 4].iter_mut().enumerate() {
                    *route = readl_relaxed(base + GICD_ITARGETSR + irq + word * 4);
                }
            });
        }
    }

    unsafe fn restore_distributor(
        config: &Self::Config,
        irq_count: usize,
        banks: &[SpiBank<Self::SpiRoutes>],
        control: u32,
        timeout: Tick,
    ) {
        let base = Self::distributor(config);
        // SAFETY: This core has exclusive access to the distributor. The snapshot comes
        // from the same controller.
        unsafe {
            power::restore_distributor::<Self>(
                base,
                irq_count,
                banks,
                control,
                timeout,
                |irq, count, routes| {
                    for (word, &route) in routes[..count / 4].iter().enumerate() {
                        writel_relaxed(base + GICD_ITARGETSR + irq + word * 4, route);
                    }
                },
            );
        }
    }
}

const fn cpu_interface<C: KernelConfig>(config: &GicV2Config) -> usize {
    arch::phys_to_device::<C>(config.cpu_interface())
}
