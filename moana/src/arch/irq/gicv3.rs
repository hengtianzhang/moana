// SPDX-License-Identifier: Apache-2.0
//! 内核的 `GICv3` 分发器、重分发器和系统寄存器操作。

use core::arch::asm;
use core::hint;

use moa_boot::{FIRST_SPI, GicV3Config, MAX_GIC_IRQS, MmioRanges};
use moa_mmio::{readl_relaxed, readq_relaxed, writel_relaxed, writeq_relaxed};
use moa_sizes::Sizes;
use moa_uapi::{PhysAddr, PhysRange};

use super::dispatch::{IrqAck, Irqchip};
use super::power::{self, LocalBank, SpiBank};
use crate::arch;

const GICD_IROUTER: usize = 0x6000;
const GICD_RWP: u32 = 1 << 31;
const GICR_RWP: u32 = 1 << 3;
const GICR_WAKER: usize = 0x14;
const GICR_ISPENDR0: usize = 0x200;
const GICD_DS: u32 = 1 << 6;

pub(super) struct LocalSnapshot {
    bank: LocalBank,
    control: u32,
    mask: u32,
    binary_point: u32,
    group1_enable: u64,
    group0_enable: Option<u64>,
}

pub(super) struct GicV3;

impl GicV3 {
    pub(super) fn local_base(config: &GicV3Config, gicr: PhysAddr) -> usize {
        let sgi = gicr.value() + u64::SZ_64K;
        assert!(
            config
                .redistributors()
                .iter()
                .any(|range| { range.start <= gicr && sgi + u64::SZ_64K <= range.end.value() })
        );
        arch::phys_to_device(PhysAddr::from(sgi))
    }

    pub(super) unsafe fn send_ipi_groups(operands: &[u64]) {
        moa_barrier::inner_store_complete();
        for &operand in operands {
            // SAFETY: 配置阶段为每个已校验的亲和组生成了一个操作数。
            unsafe { write_sgi(operand) };
        }
        moa_barrier::context_sync();
        moa_barrier::system_complete();
    }
}

impl const MmioRanges<GicV3Config> for GicV3 {
    fn mmio_ranges(config: &GicV3Config) -> &[PhysRange] {
        GicV3Config::mmio_ranges(config)
    }
}

impl Irqchip for GicV3 {
    type Config = GicV3Config;
    type LocalSnapshot = LocalSnapshot;

    unsafe fn acknowledge(_config: &Self::Config) -> IrqAck {
        let value: u64;
        // SAFETY: 本核 IRQ 已屏蔽，IAR 只由异常入口读取。
        unsafe { asm!("mrs {}, icc_iar1_el1", out(reg) value, options(nostack)) };
        let intid = (value & 0xff_ffff) as u32;
        IrqAck { intid, token: intid }
    }

    #[inline(always)]
    unsafe fn end(_config: &Self::Config, ack: IrqAck) {
        moa_barrier::system_complete();
        // SAFETY: token 来自本次确认操作，EOImode=0。
        unsafe {
            asm!("msr icc_eoir1_el1, {irq}", "isb", irq = in(reg) u64::from(ack.token), options(nostack));
        }
    }

    unsafe fn pending(_config: &Self::Config) -> bool {
        let irq: u64;
        // SAFETY: 系统寄存器接口已启用，HPPIR 只查询待处理状态。
        unsafe { asm!("mrs {}, icc_hppir1_el1", out(reg) irq, options(nostack)) };
        (irq & 0xff_ffff) < u64::from(MAX_GIC_IRQS)
    }

    #[inline(always)]
    unsafe fn set_masked(config: &Self::Config, local: usize, intid: u32, masked: bool) {
        let base = interrupt_base(config, local, intid);
        // SAFETY: 调用方保证中断号有效，SGI/PPI 使用本核独占的重分发器。
        unsafe {
            power::set_masked(base, intid, masked);
            if masked {
                let (status, rwp) = if (intid as usize) < FIRST_SPI {
                    (redistributor(local), GICR_RWP)
                } else {
                    (base, GICD_RWP)
                };
                while readl_relaxed(status) & rwp != 0 {
                    hint::spin_loop();
                }
                moa_barrier::system_complete();
            }
        }
    }

    unsafe fn irq_enabled(config: &Self::Config, local: usize, intid: u32) -> bool {
        // SAFETY: 当前板型已经映射对应的中断寄存器窗口。
        unsafe { power::irq_enabled(interrupt_base(config, local, intid), intid) }
    }

    #[inline(always)]
    unsafe fn send_ipi(_config: &Self::Config, encoded_sgi: u64, local_only: bool) {
        moa_barrier::inner_store_complete();
        // SAFETY: 编码已包含编号、亲和组和组内目标掩码。
        unsafe { write_sgi(encoded_sgi) };
        moa_barrier::context_sync();
        if !local_only {
            moa_barrier::system_complete();
        }
    }

    unsafe fn save_local(config: &Self::Config, local: usize) -> Self::LocalSnapshot {
        let (control, mask, binary_point, group1_enable);
        // SAFETY: 当前核独占已启用的 GICv3 接口。
        unsafe {
            asm!("mrs {:x}, icc_ctlr_el1", "mrs {:x}, icc_pmr_el1", "mrs {:x}, icc_bpr1_el1",
                 "mrs {}, icc_igrpen1_el1", out(reg) control, out(reg) mask,
                 out(reg) binary_point, out(reg) group1_enable, options(nostack));
            let bank = LocalBank::save(local);
            let group0_enable = if readl_relaxed(distributor(config)) & GICD_DS != 0 {
                let enabled: u64;
                asm!("mrs {}, icc_igrpen0_el1", out(reg) enabled, options(nostack));
                Some(enabled)
            } else {
                None
            };
            LocalSnapshot { bank, control, mask, binary_point, group1_enable, group0_enable }
        }
    }

    unsafe fn quiesce_local(
        config: &Self::Config,
        local: usize,
        saved: &Self::LocalSnapshot,
    ) -> bool {
        // SAFETY: 已保存本核接口。双安全状态的 Group 0 由固件管理。
        unsafe {
            if saved.group0_enable.is_some() {
                asm!("msr icc_igrpen0_el1, xzr", options(nostack));
            }
            asm!("msr icc_igrpen1_el1, xzr", "isb", options(nostack));
            redist_sleep(config, local, true)
        }
    }

    unsafe fn restore_local(config: &Self::Config, local: usize, saved: &Self::LocalSnapshot) {
        // SAFETY: 本核独占重分发器。唤醒完成后恢复本地中断和 CPU 接口。
        unsafe {
            assert!(redist_sleep(config, local, false));
            let sre: u64;
            asm!("mrs {}, icc_sre_el1", out(reg) sre, options(nostack));
            asm!("msr icc_sre_el1, {}", "isb", in(reg) sre | 1, options(nostack));
            saved.bank.restore(local, |pending| writel_relaxed(local + GICR_ISPENDR0, pending));
            assert!(power::wait_bits(redistributor(local), GICR_RWP, 0));
            asm!("msr icc_ctlr_el1, {:x}", "msr icc_pmr_el1, {:x}", "msr icc_bpr1_el1, {:x}",
                 "isb", "msr icc_igrpen1_el1, {}", "isb", in(reg) saved.control,
                 in(reg) saved.mask, in(reg) saved.binary_point, in(reg) saved.group1_enable,
                 options(nostack));
            if let Some(enabled) = saved.group0_enable {
                asm!("msr icc_igrpen0_el1, {}", "isb", in(reg) enabled, options(nostack));
            }
        }
        moa_barrier::system_complete();
    }

    unsafe fn save_distributor(
        config: &Self::Config,
        irq_count: usize,
        banks: &mut [SpiBank],
    ) -> u32 {
        let base = distributor(config);
        // SAFETY: 本核独占分发器，GICv3 使用 64 位亲和路由寄存器。
        unsafe {
            power::save_distributor(base, irq_count, banks, |irq| {
                readq_relaxed(base + GICD_IROUTER + irq * 8)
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
            power::restore_distributor(
                base,
                irq_count,
                banks,
                control,
                7,
                GICD_RWP,
                |irq, route| {
                    writeq_relaxed(base + GICD_IROUTER + irq * 8, route);
                },
            );
        }
    }
}

const fn distributor(config: &GicV3Config) -> usize {
    arch::phys_to_device(config.distributor())
}

const fn redistributor(local: usize) -> usize {
    local - usize::SZ_64K
}

const fn interrupt_base(config: &GicV3Config, local: usize, intid: u32) -> usize {
    if (intid as usize) < FIRST_SPI { local } else { distributor(config) }
}

unsafe fn redist_sleep(config: &GicV3Config, local: usize, sleep: bool) -> bool {
    // SAFETY: 当前核独占 GICR_WAKER，双安全状态下由固件管理。
    unsafe {
        if readl_relaxed(distributor(config)) & GICD_DS == 0 {
            return true;
        }
        let waker = redistributor(local) + GICR_WAKER;
        let old = readl_relaxed(waker);
        if ((old & 2) != 0) != sleep && !power::wait_bits(waker, 4, (old & 2) << 1) {
            return false;
        }
        writel_relaxed(waker, (old & !2) | (u32::from(sleep) << 1));
        power::wait_bits(waker, 4, u32::from(sleep) << 2)
    }
}

unsafe fn write_sgi(encoded_sgi: u64) {
    // SAFETY: 系统寄存器接口已启用，操作数来自已配置的 IPI 能力。
    unsafe { asm!("msr icc_sgi1r_el1, {}", in(reg) encoded_sgi, options(nostack)) };
}
