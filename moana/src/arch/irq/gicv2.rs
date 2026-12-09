// SPDX-License-Identifier: Apache-2.0
//! 内核的 `GICv2` MMIO 操作。

use core::array;

use moa_boot::{BootCpu, GicV2Config, MAX_GIC_IRQS, MmioRanges};
use moa_mmio::{readb_relaxed, readl_relaxed, writeb_relaxed, writel_relaxed};
use moa_uapi::{IpiNumber, PhysRange};

use super::common;
use super::dispatch::{IrqAck, Irqchip};
use super::power::{self, LocalBank, SpiBank};
use crate::arch;

const GICD_ITARGETSR: usize = 0x800;
const GICD_SGIR: usize = 0xf00;
const GICD_SPENDSGIR: usize = 0xf20;

const GICC_CTLR: usize = 0x000;
const GICC_PMR: usize = 0x004;
const GICC_BPR: usize = 0x008;
const GICC_IAR: usize = 0x00c;
const GICC_EOIR: usize = 0x010;
const GICC_HPPIR: usize = 0x018;

const GICC_INTID_MASK: u32 = 0x3ff;

const SGIR_TARGET_SHIFT: u32 = 16;

pub(super) struct LocalSnapshot {
    bank: LocalBank,
    sgi_sources: [u8; 16],
    control: u32,
    mask: u32,
    binary_point: u32,
}

pub(super) struct GicV2;

impl const MmioRanges<GicV2Config> for GicV2 {
    fn mmio_ranges(config: &GicV2Config) -> &[PhysRange] {
        GicV2Config::mmio_ranges(config)
    }
}

impl Irqchip for GicV2 {
    type Config = GicV2Config;
    type IpiTarget = u8;
    type LocalSnapshot = LocalSnapshot;

    #[inline(always)]
    unsafe fn acknowledge(config: &Self::Config) -> IrqAck {
        // SAFETY: 启动已映射本核 CPU 接口，调用时本核 IRQ 已屏蔽。
        let token = unsafe { readl_relaxed(cpu_interface(config) + GICC_IAR) };
        IrqAck { intid: token & GICC_INTID_MASK, token }
    }

    #[inline(always)]
    unsafe fn end(config: &Self::Config, ack: IrqAck) {
        moa_barrier::system_complete();
        // SAFETY: token 来自本次确认操作，EOImode=0。
        unsafe { writel_relaxed(cpu_interface(config) + GICC_EOIR, ack.token) };
    }

    #[inline(always)]
    unsafe fn pending(config: &Self::Config) -> bool {
        // SAFETY: 启动已映射本地 CPU 接口，HPPIR 只读。
        let intid = unsafe { readl_relaxed(cpu_interface(config) + GICC_HPPIR) } & GICC_INTID_MASK;
        intid < MAX_GIC_IRQS
    }

    #[inline(always)]
    unsafe fn set_masked(config: &Self::Config, _: usize, intid: u32, masked: bool) {
        // SAFETY: 本核的银行化分发器寄存器有效，中断号已校验。
        unsafe { common::set_masked(distributor(config), intid, masked) };
        moa_barrier::system_complete();
    }

    #[inline(always)]
    unsafe fn irq_enabled(config: &Self::Config, intid: u32) -> bool {
        // SAFETY: 已验证分发器和中断号。
        unsafe { common::irq_enabled(distributor(config), intid) }
    }

    #[inline(always)]
    fn ipi_group_count(_: &[BootCpu]) -> usize {
        1
    }

    #[inline(always)]
    fn encode_ipi(
        number: IpiNumber,
        mut targets: impl Iterator<Item = Self::IpiTarget>,
        operands: &mut [u64],
    ) -> usize {
        let Some(first) = targets.next() else { return 0 };
        let mask = targets.fold(first, |mask, target| mask | target);
        operands[0] = (u64::from(mask) << SGIR_TARGET_SHIFT) | number.value();
        1
    }

    #[inline(always)]
    unsafe fn send_ipi(config: &Self::Config, operands: &[u64], _: bool) {
        let encoded_sgi = operands[0];
        moa_barrier::inner_store_complete();
        // SAFETY: 编码已经包含 SGI 编号和硬件目标掩码。
        unsafe { writel_relaxed(distributor(config) + GICD_SGIR, encoded_sgi.truncate()) };
        moa_barrier::system_complete();
    }

    unsafe fn save_local(config: &Self::Config, _: usize) -> Self::LocalSnapshot {
        let local = distributor(config);
        let interface = cpu_interface(config);
        // SAFETY: 当前核独占本地中断接口。
        unsafe {
            let control = readl_relaxed(interface + GICC_CTLR);
            let mask = readl_relaxed(interface + GICC_PMR);
            let binary_point = readl_relaxed(interface + GICC_BPR);
            let bank = LocalBank::save(local);
            let sgi_sources = array::from_fn(|irq| readb_relaxed(local + GICD_SPENDSGIR + irq));
            LocalSnapshot { bank, sgi_sources, control, mask, binary_point }
        }
    }

    unsafe fn quiesce_local(config: &Self::Config, _: usize, saved: &Self::LocalSnapshot) -> bool {
        // SAFETY: 当前核已保存接口配置，并且 IRQ 已屏蔽。
        unsafe { writel_relaxed(cpu_interface(config) + GICC_CTLR, saved.control & !3) };
        moa_barrier::system_complete();
        true
    }

    unsafe fn restore_local(config: &Self::Config, _: usize, saved: &Self::LocalSnapshot) {
        let local = distributor(config);
        // SAFETY: 当前核独占接口，先恢复银行化中断，再开启 CPU 接口。
        unsafe {
            saved.bank.restore(local, |pending| {
                for (irq, &sources) in saved.sgi_sources.iter().enumerate() {
                    if sources != 0 {
                        writeb_relaxed(local + GICD_SPENDSGIR + irq, sources);
                    }
                }
                writel_relaxed(local + common::ISPENDR, pending & 0xffff_0000);
            });
            let interface = cpu_interface(config);
            writel_relaxed(interface + GICC_PMR, saved.mask);
            writel_relaxed(interface + GICC_BPR, saved.binary_point);
            writel_relaxed(interface + GICC_CTLR, saved.control);
        }
        moa_barrier::system_complete();
    }

    unsafe fn save_distributor(
        config: &Self::Config,
        irq_count: usize,
        banks: &mut [SpiBank],
    ) -> u32 {
        let base = distributor(config);
        // SAFETY: 本核独占分发器，GICv2 路由按中断号逐字节保存。
        unsafe {
            power::save_distributor(base, irq_count, banks, |irq| {
                u64::from(readb_relaxed(base + GICD_ITARGETSR + irq))
            })
        }
    }

    unsafe fn restore_distributor(
        config: &Self::Config,
        irq_count: usize,
        banks: &[SpiBank],
        control: u32,
    ) {
        let base = distributor(config);
        // SAFETY: 本核独占分发器，快照来自同一控制器。
        unsafe {
            power::restore_distributor(base, irq_count, banks, control, 3, 0, |irq, target| {
                writeb_relaxed(base + GICD_ITARGETSR + irq, target.truncate());
            });
        }
    }
}

const fn distributor(config: &GicV2Config) -> usize {
    arch::phys_to_device(config.distributor())
}

const fn cpu_interface(config: &GicV2Config) -> usize {
    arch::phys_to_device(config.cpu_interface())
}
