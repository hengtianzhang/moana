// SPDX-License-Identifier: Apache-2.0
//! 内核的 `GICv3` 分发器、重分发器和系统寄存器操作。

use moa_boot::{BootCpu, FIRST_SPI, GicV3Config, MmioRanges};
use moa_mmio::{readl_relaxed, readq_relaxed, writel_relaxed, writeq_relaxed};
use moa_sizes::Sizes;
use moa_uapi::{IpiNumber, PhysRange};

use super::common;
use super::dispatch::{IrqAck, Irqchip};
use super::power::{self, LocalBank, SpiBank};
use crate::arch;

const GICD_IROUTER: usize = 0x6000;
const GICD_RWP: u32 = 1 << 31;
const GICR_RWP: u32 = 1 << 3;
const GICR_WAKER: usize = 0x14;
const GICR_SGI_OFFSET: usize = usize::SZ_64K;
const GICD_DS: u32 = 1 << 6;

const SGI_TARGET_LIST: u64 = u16::MAX as u64;
const SGI_INTID_SHIFT: u32 = 24;

pub(super) struct LocalSnapshot {
    bank: LocalBank,
    control: u32,
    mask: u32,
    binary_point: u32,
    group1_enable: u64,
    group0_enable: Option<u64>,
}

pub(super) struct GicV3;

impl const MmioRanges<GicV3Config> for GicV3 {
    fn mmio_ranges(config: &GicV3Config) -> &[PhysRange] {
        GicV3Config::mmio_ranges(config)
    }
}

impl Irqchip for GicV3 {
    type Config = GicV3Config;
    type IpiTarget = u64;
    type LocalSnapshot = LocalSnapshot;
    type SpiRoutes = [u64; 32];

    const DISTRIBUTOR_RWP: u32 = GICD_RWP;

    #[inline(always)]
    fn distributor(config: &Self::Config) -> usize {
        arch::phys_to_device(config.distributor())
    }

    #[inline(always)]
    unsafe fn acknowledge(_: &Self::Config) -> IrqAck {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                use core::arch::asm;

                let value: u64;
                // SAFETY: 本核 IRQ 已屏蔽，IAR 只由异常入口读取。
                unsafe { asm!("mrs {}, icc_iar1_el1", out(reg) value, options(nostack)) };
                let intid = (value & 0xff_ffff) as u32;
                IrqAck { intid, token: intid }
            }
            _ => unreachable!(),
        }
    }

    #[inline(always)]
    unsafe fn end(_: &Self::Config, ack: IrqAck) {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                use core::arch::asm;

                moa_barrier::system_complete();
                // SAFETY: token 来自本次确认操作，EOImode=0。
                unsafe {
                    asm!("msr icc_eoir1_el1, {irq}", "isb", irq = in(reg) u64::from(ack.token), options(nostack));
                }
            }
            _ => { let _ = ack; unreachable!() },
        }
    }

    #[inline(always)]
    unsafe fn pending(_: &Self::Config) -> bool {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                use core::arch::asm;

                use moa_boot::MAX_GIC_IRQS;

                let irq: u64;
                // SAFETY: 系统寄存器接口已启用，HPPIR 只查询待处理状态。
                unsafe { asm!("mrs {}, icc_hppir1_el1", out(reg) irq, options(nostack)) };
                (irq & 0xff_ffff) < u64::from(MAX_GIC_IRQS)
            }
            _ => unreachable!(),
        }
    }

    #[inline(always)]
    unsafe fn set_masked(config: &Self::Config, cpuid: usize, intid: u32, masked: bool) {
        let (base, status, rwp) = if (intid as usize) < FIRST_SPI {
            let rd = redistributor(config, cpuid);
            (rd + GICR_SGI_OFFSET, rd, GICR_RWP)
        } else {
            let dist = Self::distributor(config);
            (dist, dist, GICD_RWP)
        };
        // SAFETY: 调用方保证中断号有效，SGI/PPI 使用本核独占的重分发器。
        unsafe {
            common::set_masked(base, intid, masked);
            if masked {
                while readl_relaxed(status) & rwp != 0 {
                    moa_barrier::cpu_relax();
                }
                moa_barrier::system_complete();
            }
        }
    }

    #[moa_sec_macros::init]
    fn ipi_group_count(cpus: &[BootCpu]) -> usize {
        let mut count = 0;
        for (index, cpu) in cpus.iter().enumerate() {
            let group = sgi_target(cpu.affinity) & !SGI_TARGET_LIST;
            if !cpus[..index]
                .iter()
                .any(|previous| sgi_target(previous.affinity) & !SGI_TARGET_LIST == group)
            {
                count += 1;
            }
        }
        count
    }

    fn encode_ipi(
        number: IpiNumber,
        targets: impl Iterator<Item = Self::IpiTarget>,
        operands: &mut [u64],
    ) -> usize {
        let intid = number.value() << SGI_INTID_SHIFT;
        let mut count = 0;
        for affinity in targets {
            let operand = sgi_target(affinity) | intid;
            let group = operand & !SGI_TARGET_LIST;
            if let Some(existing) =
                operands[..count].iter_mut().find(|existing| **existing & !SGI_TARGET_LIST == group)
            {
                *existing |= operand;
            } else {
                operands[count] = operand;
                count += 1;
            }
        }
        count
    }

    #[inline(always)]
    unsafe fn send_ipi(_config: &Self::Config, operands: &[u64], local_only: bool) {
        moa_barrier::inner_store_complete();
        for &operand in operands {
            // SAFETY: 配置阶段为每个已校验的亲和组生成了一个操作数。
            unsafe { write_sgi(operand) };
        }
        moa_barrier::context_sync();
        if !local_only {
            moa_barrier::system_complete();
        }
    }

    unsafe fn save_local(config: &Self::Config, cpuid: usize) -> Self::LocalSnapshot {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                use core::arch::asm;

                let (control, mask, binary_point, group1_enable);
                // SAFETY: 当前核独占已启用的 GICv3 接口。
                unsafe {
                    asm!("mrs {:x}, icc_ctlr_el1", "mrs {:x}, icc_pmr_el1", "mrs {:x}, icc_bpr1_el1",
                         "mrs {}, icc_igrpen1_el1", out(reg) control, out(reg) mask,
                         out(reg) binary_point, out(reg) group1_enable, options(nostack));
                    let sgi = redistributor(config, cpuid) + GICR_SGI_OFFSET;
                    let bank = LocalBank::save(sgi);
                    let group0_enable = if readl_relaxed(Self::distributor(config)) & GICD_DS != 0 {
                        let enabled: u64;
                        asm!("mrs {}, icc_igrpen0_el1", out(reg) enabled, options(nostack));
                        Some(enabled)
                    } else {
                        None
                    };
                    LocalSnapshot { bank, control, mask, binary_point, group1_enable, group0_enable }
                }
            }
            _ => { let _ = (config, cpuid); unreachable!() },
        }
    }

    unsafe fn quiesce_local(
        config: &Self::Config,
        cpuid: usize,
        saved: &Self::LocalSnapshot,
    ) -> bool {
        // SAFETY: 已保存本核接口。双安全状态的 Group 0 由固件管理。
        unsafe {
            quiesce_cpu_interface(saved.group0_enable.is_some());
            redist_sleep(config, redistributor(config, cpuid), true)
        }
    }

    unsafe fn restore_local(config: &Self::Config, cpuid: usize, saved: &Self::LocalSnapshot) {
        let rd = redistributor(config, cpuid);
        let sgi = rd + GICR_SGI_OFFSET;
        // SAFETY: 本核独占重分发器。唤醒完成后恢复本地中断和 CPU 接口。
        unsafe {
            assert!(redist_sleep(config, rd, false));
            enable_system_registers();
            saved.bank.restore(sgi, |pending| writel_relaxed(sgi + common::ISPENDR, pending));
            assert!(common::wait_bits(rd, GICR_RWP, 0));
            restore_cpu_interface(saved);
        }
        moa_barrier::system_complete();
    }

    unsafe fn save_distributor(
        config: &Self::Config,
        irq_count: usize,
        banks: &mut [SpiBank<Self::SpiRoutes>],
    ) -> u32 {
        let base = Self::distributor(config);
        // SAFETY: 本核独占分发器，GICv3 使用 64 位亲和路由寄存器。
        unsafe {
            power::save_distributor(base, irq_count, banks, |irq, count, routes| {
                for (offset, route) in routes[..count].iter_mut().enumerate() {
                    *route = readq_relaxed(base + GICD_IROUTER + (irq + offset) * 8);
                }
            })
        }
    }

    unsafe fn restore_distributor(
        config: &Self::Config,
        irq_count: usize,
        banks: &[SpiBank<Self::SpiRoutes>],
        control: u32,
    ) {
        let base = Self::distributor(config);
        // SAFETY: 本核独占分发器，快照来自同一控制器。
        unsafe {
            power::restore_distributor(
                base,
                irq_count,
                banks,
                control,
                7,
                GICD_RWP,
                |irq, count, routes| {
                    for (offset, &route) in routes[..count].iter().enumerate() {
                        writeq_relaxed(base + GICD_IROUTER + (irq + offset) * 8, route);
                    }
                },
            );
        }
    }
}

const fn redistributor(config: &GicV3Config, cpuid: usize) -> usize {
    arch::phys_to_device(config.redistributors()[cpuid].start)
}

unsafe fn redist_sleep(config: &GicV3Config, rd: usize, sleep: bool) -> bool {
    // SAFETY: 当前核独占 GICR_WAKER，双安全状态下由固件管理。
    unsafe {
        if readl_relaxed(GicV3::distributor(config)) & GICD_DS == 0 {
            return true;
        }
        let waker = rd + GICR_WAKER;
        let old = readl_relaxed(waker);
        if ((old & 2) != 0) != sleep && !common::wait_bits(waker, 4, (old & 2) << 1) {
            return false;
        }
        writel_relaxed(waker, (old & !2) | (u32::from(sleep) << 1));
        common::wait_bits(waker, 4, u32::from(sleep) << 2)
    }
}

unsafe fn quiesce_cpu_interface(group0: bool) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::arch::asm;

            // SAFETY: 本核已保存接口配置并屏蔽 IRQ。
            unsafe {
                if group0 {
                    asm!("msr icc_igrpen0_el1, xzr", options(nostack));
                }
                asm!("msr icc_igrpen1_el1, xzr", "isb", options(nostack));
            }
        }
        _ => { let _ = group0; unreachable!() }
    }
}

unsafe fn enable_system_registers() {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::arch::asm;

            let sre: u64;
            // SAFETY: 本核独占重分发器和 CPU 接口。
            unsafe {
                asm!("mrs {}, icc_sre_el1", out(reg) sre, options(nostack));
                asm!("msr icc_sre_el1, {}", "isb", in(reg) sre | 1, options(nostack));
            }
        }
        _ => unreachable!(),
    }
}

unsafe fn restore_cpu_interface(saved: &LocalSnapshot) {
    let LocalSnapshot { control, mask, binary_point, group1_enable, group0_enable, .. } = saved;
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: 本核已恢复银行化中断寄存器，可开启 CPU 接口。
            unsafe {
                core::arch::asm!("msr icc_ctlr_el1, {:x}", "msr icc_pmr_el1, {:x}", "msr icc_bpr1_el1, {:x}",
                     "isb", "msr icc_igrpen1_el1, {}", "isb", in(reg) *control,
                     in(reg) *mask, in(reg) *binary_point, in(reg) *group1_enable,
                     options(nostack));
                if let Some(enabled) = group0_enable {
                    core::arch::asm!("msr icc_igrpen0_el1, {}", "isb", in(reg) *enabled, options(nostack));
                }
            }
        }
        _ => { let _ = (control, mask, binary_point, group1_enable, group0_enable); unreachable!() }
    }
}

/// 编码一个核的 Aff3、Aff2、Aff1、RS 和核在目标列表中的位。
const fn sgi_target(affinity: u64) -> u64 {
    ((affinity >> 32) & 255) << 48
        | ((affinity >> 16) & 255) << 32
        | ((affinity >> 8) & 255) << 16
        | ((affinity & 255) >> 4) << 44
        | 1 << (affinity & 15)
}

unsafe fn write_sgi(encoded_sgi: u64) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::arch::asm;

            // SAFETY: 系统寄存器接口已启用，操作数来自已配置的 IPI 能力。
            unsafe { asm!("msr icc_sgi1r_el1, {}", in(reg) encoded_sgi, options(nostack)) };
        }
        _ => { let _ = encoded_sgi; unreachable!() }
    }
}
