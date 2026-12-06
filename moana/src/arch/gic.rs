// SPDX-License-Identifier: Apache-2.0
//! 使用加载器已配置的本核 GIC 接口和 SPI 路由。
use core::arch::asm;
use core::{array, hint};

use moa_boot::BootCpu;
use moa_sizes::Sizes;

use crate::arch;
use crate::config::{IrqchipConfig, KernelConfig};

#[inline]
const fn distributor<C: KernelConfig>() -> usize {
    let (IrqchipConfig::GicV2 { distributor, .. } | IrqchipConfig::GicV3 { distributor, .. }) =
        C::IRQCHIP;
    arch::phys_to_device(distributor)
}

#[inline]
const fn cpu_interface<C: KernelConfig>() -> usize {
    let IrqchipConfig::GicV2 { cpu_interface, .. } = C::IRQCHIP else { unreachable!() };
    arch::phys_to_device(cpu_interface)
}

// GICD 与 GICR 的 SGI 帧使用相同的组、优先级、使能和触发配置偏移。
const IGROUPR: usize = 0x080;
const ISENABLER: usize = 0x100;
const ICENABLER: usize = 0x180;
const ISPENDR: usize = 0x200;
const IPRIORITYR: usize = 0x400;
const ICFGR: usize = 0xc00;
const GICD_ITARGETSR: usize = 0x800;
const GICD_SPENDSGIR: usize = 0xf20;
const GICD_IROUTER: usize = 0x6000;

const GICV2_MAX_CPUS: usize = u8::BITS as usize;

#[derive(Debug)]
pub(crate) struct Gic {
    sgi: usize,
    targets: [u8; GICV2_MAX_CPUS],
}

impl Gic {
    pub(crate) const fn new() -> Self {
        Self { sgi: 0, targets: [0; GICV2_MAX_CPUS] }
    }

    pub(crate) unsafe fn bind<C: KernelConfig>(
        &mut self,
        cpus: &[BootCpu],
        cpuid: usize,
        data: &[u8],
    ) {
        // SAFETY: 本核已映射 IRQCHIP，只在启动时设置本实例的寄存器地址。
        unsafe {
            match C::IRQCHIP {
                IrqchipConfig::GicV2 { .. } => {
                    self.targets[..cpus.len()].copy_from_slice(data);
                },
                IrqchipConfig::GicV3 { redistributors, .. } => {
                    assert!(data.is_empty());

                    let affinity = cpus[cpuid].affinity;
                    let affinity = (affinity >> 32) << 24 | (affinity & 0xff_ffff);
                    'regions: for range in redistributors {
                        let mut addr = arch::phys_to_device(range.start);
                        let end = arch::phys_to_device(range.end);
                        while end.saturating_sub(addr) >= usize::SZ_128K {
                            let typer = moa_mmio::readq_relaxed(addr + 8);
                            if typer >> 32 == affinity {
                                self.sgi = addr + usize::SZ_64K;
                                break 'regions;
                            }
                            if typer & 16 != 0 {
                                break;
                            }
                            addr += if typer & 2 != 0 { usize::SZ_256K } else { usize::SZ_128K };
                        }
                    }
                    assert!(self.sgi != 0);
                },
            }
            let typer = moa_mmio::readl_relaxed(distributor::<C>() + 4);
            assert_eq!(C::IRQCHIP.irq_count(), (((typer & 31) + 1) * 32).min(1020));
        }
    }

    pub(crate) unsafe fn send_ipi<C: KernelConfig>(
        &self,
        number: u8,
        cpus: &[BootCpu],
        cpu: usize,
        local: bool,
    ) {
        // SAFETY: 能力绑定启动核集合，加载器已设置 SGI 路由。
        unsafe {
            moa_barrier::inner_store_complete();
            if matches!(C::IRQCHIP, IrqchipConfig::GicV2 { .. }) {
                let target = self.targets[cpu];
                moa_mmio::writel_relaxed(
                    distributor::<C>() + 0xf00,
                    u32::from(target) << 16 | u32::from(number),
                );
            } else {
                let affinity = cpus[cpu].affinity;
                let sgi = ((affinity >> 32) & 255) << 48
                    | ((affinity >> 16) & 255) << 32
                    | u64::from(number) << 24
                    | ((affinity >> 8) & 255) << 16
                    | ((affinity & 255) >> 4) << 44
                    | 1 << (affinity & 15);
                asm!("msr icc_sgi1r_el1, {}", "isb", in(reg) sgi, options(nostack));
            }
            // 远端投递和 GICv2 的 MMIO 写入在返回前同步。
            if !local || matches!(C::IRQCHIP, IrqchipConfig::GicV2 { .. }) {
                moa_barrier::system_complete();
            }
        }
    }

    pub(crate) unsafe fn mask_irq<C: KernelConfig>(&self, irq: u32, masked: bool) {
        // SAFETY: 调用者按 GIC 实现数量验证 INTID；SGI/PPI 访问本核再分发器。
        unsafe {
            let base = if matches!(C::IRQCHIP, IrqchipConfig::GicV3 { .. }) && irq < 32 {
                self.sgi
            } else {
                distributor::<C>()
            };
            // PPI 和 SPI 可能来自外设。解除屏蔽前先完成驱动对中断源的清除。
            if !masked && irq >= 16 {
                moa_barrier::system_complete();
            }
            moa_mmio::writel_relaxed(
                base + (if masked { ICENABLER } else { ISENABLER }) + (irq / 32) as usize * 4,
                1 << (irq % 32),
            );
            if matches!(C::IRQCHIP, IrqchipConfig::GicV3 { .. }) {
                // RWP 只跟踪禁用写。使能写由 GIC 接收后即可返回。
                if !masked {
                    return;
                }
                if irq < 32 {
                    while moa_mmio::readl_relaxed(self.sgi - usize::SZ_64K) & (1 << 3) != 0 {
                        hint::spin_loop();
                    }
                } else {
                    while moa_mmio::readl_relaxed(distributor::<C>()) & (1 << 31) != 0 {
                        hint::spin_loop();
                    }
                }
            }
            moa_barrier::system_complete();
        }
    }

    /// 确认中断，分别返回 EOI 所需的原值和供内核分发的 INTID。
    pub(super) unsafe fn acknowledge(config: &IrqchipConfig) -> (u32, u32) {
        // SAFETY: 本核 IRQ 已屏蔽，只有此入口读取 IAR。
        unsafe {
            match *config {
                IrqchipConfig::GicV2 { cpu_interface, .. } => {
                    let base = arch::phys_to_device(cpu_interface);
                    let ack = moa_mmio::readl_relaxed(base + 0xc);
                    (ack, ack & 1023)
                },
                IrqchipConfig::GicV3 { .. } => {
                    let ack: u64;
                    asm!("mrs {}, icc_iar1_el1", out(reg) ack, options(nostack));
                    let irq = (ack & 0xff_ffff) as u32;
                    (irq, irq)
                },
            }
        }
    }

    /// 是否存在等待本核处理的真实中断，不确认或改变 pending 状态。
    pub(super) fn pending<C: KernelConfig>() -> bool {
        // SAFETY: HPPIR 只报告最高优先级 pending 中断，IRQ 屏蔽不影响读取。
        let irq = unsafe {
            if matches!(C::IRQCHIP, IrqchipConfig::GicV2 { .. }) {
                moa_mmio::readl_relaxed(cpu_interface::<C>() + 0x18) & 1023
            } else {
                let irq: u64;
                asm!("mrs {irq}, icc_hppir1_el1", irq = out(reg) irq, options(nostack));
                (irq & 0xff_ffff) as u32
            }
        };
        irq < 1020
    }

    pub(super) unsafe fn end<C: KernelConfig>(irq: u32) {
        moa_barrier::system_complete();
        // SAFETY: irq 是本次 IAR 返回的有效 INTID，EOImode=0 同时完成停用。
        unsafe {
            if matches!(C::IRQCHIP, IrqchipConfig::GicV2 { .. }) {
                moa_mmio::writel_relaxed(cpu_interface::<C>() + 0x10, irq);
            } else {
                asm!("msr icc_eoir1_el1, {irq}", "isb", irq = in(reg) u64::from(irq), options(nostack));
            }
        }
    }

    const fn local_base<C: KernelConfig>(&self) -> usize {
        if matches!(C::IRQCHIP, IrqchipConfig::GicV2 { .. }) {
            distributor::<C>()
        } else {
            self.sgi
        }
    }

    unsafe fn redist_sleep<C: KernelConfig>(&self, sleep: bool) -> bool {
        unsafe {
            if moa_mmio::readl_relaxed(distributor::<C>()) & (1 << 6) == 0 {
                // 双安全状态下由安全固件管理 WAKER。
                return true;
            }
            let waker = self.sgi - usize::SZ_64K + 0x14;
            let old = moa_mmio::readl_relaxed(waker);
            // 已经改变 ProcessorSleep 时，先等上一步握手完成再反转请求。
            if ((old & 2) != 0) != sleep && !wait_bits(waker, 4, (old & 2) << 1) {
                return false;
            }
            moa_mmio::writel_relaxed(waker, (old & !2) | (u32::from(sleep) << 1));
            wait_bits(waker, 4, u32::from(sleep) << 2)
        }
    }
}

unsafe fn wait_bits(addr: usize, mask: u32, value: u32) -> bool {
    for _ in 0..1_000_000 {
        if unsafe { moa_mmio::readl_relaxed(addr) } & mask == value {
            return true;
        }
        hint::spin_loop();
    }
    false
}

/// 本核银行化中断和 CPU 接口的运行期状态。
pub(super) struct LocalState {
    enabled: u32,
    group: u32,
    pending: u32,
    sgi_sources: [u8; 16],
    config: u32,
    priority: [u32; 8],
    control: u32,
    mask: u32,
    binary_point: u32,
    group1_enable: u64,
    group0_enable: Option<u64>,
}

impl LocalState {
    pub(super) unsafe fn save<C: KernelConfig>(gic: &Gic) -> Self {
        unsafe {
            let base = gic.local_base::<C>();
            let (control, mask, binary_point, group1_enable);
            if matches!(C::IRQCHIP, IrqchipConfig::GicV2 { .. }) {
                control = moa_mmio::readl_relaxed(cpu_interface::<C>());
                mask = moa_mmio::readl_relaxed(cpu_interface::<C>() + 4);
                binary_point = moa_mmio::readl_relaxed(cpu_interface::<C>() + 8);
                group1_enable = 0;
            } else {
                asm!("mrs {:x}, icc_ctlr_el1", "mrs {:x}, icc_pmr_el1", "mrs {:x}, icc_bpr1_el1",
                     "mrs {}, icc_igrpen1_el1", out(reg) control, out(reg) mask,
                     out(reg) binary_point, out(reg) group1_enable, options(nostack));
            }
            Self {
                enabled: moa_mmio::readl_relaxed(base + ISENABLER),
                group: moa_mmio::readl_relaxed(base + IGROUPR),
                pending: moa_mmio::readl_relaxed(base + ISPENDR),
                sgi_sources: if matches!(C::IRQCHIP, IrqchipConfig::GicV2 { .. }) {
                    array::from_fn(|irq| moa_mmio::readb_relaxed(base + GICD_SPENDSGIR + irq))
                } else {
                    [0; 16]
                },
                config: moa_mmio::readl_relaxed(base + ICFGR + 4),
                priority: array::from_fn(|i| moa_mmio::readl_relaxed(base + IPRIORITYR + 4 * i)),
                control,
                mask,
                binary_point,
                group1_enable,
                group0_enable: if matches!(C::IRQCHIP, IrqchipConfig::GicV3 { .. })
                    && moa_mmio::readl_relaxed(distributor::<C>()) & (1 << 6) != 0
                {
                    let enabled: u64;
                    asm!("mrs {}, icc_igrpen0_el1", out(reg) enabled, options(nostack));
                    Some(enabled)
                } else {
                    None
                },
            }
        }
    }

    pub(super) unsafe fn quiesce<C: KernelConfig>(&self, gic: &Gic) -> bool {
        unsafe {
            if matches!(C::IRQCHIP, IrqchipConfig::GicV2 { .. }) {
                moa_mmio::writel_relaxed(cpu_interface::<C>(), self.control & !3);
                moa_barrier::system_complete();
                true
            } else {
                if self.group0_enable.is_some() {
                    asm!("msr icc_igrpen0_el1, xzr", options(nostack));
                }
                asm!("msr icc_igrpen1_el1, xzr", "isb", options(nostack));
                gic.redist_sleep::<C>(true)
            }
        }
    }

    pub(super) unsafe fn restore<C: KernelConfig>(&self, gic: &Gic) {
        unsafe {
            if matches!(C::IRQCHIP, IrqchipConfig::GicV3 { .. }) {
                assert!(gic.redist_sleep::<C>(false));
                let sre: u64;
                asm!("mrs {}, icc_sre_el1", out(reg) sre, options(nostack));
                asm!("msr icc_sre_el1, {}", "isb", in(reg) sre | 1, options(nostack));
            }
            let base = gic.local_base::<C>();
            moa_mmio::writel_relaxed(base + IGROUPR, self.group);
            moa_mmio::writel_relaxed(base + ICFGR + 4, self.config);
            for (i, &priority) in self.priority.iter().enumerate() {
                moa_mmio::writel_relaxed(base + IPRIORITYR + 4 * i, priority);
            }
            if matches!(C::IRQCHIP, IrqchipConfig::GicV2 { .. }) {
                for (irq, &sources) in self.sgi_sources.iter().enumerate() {
                    if sources != 0 {
                        moa_mmio::writeb_relaxed(base + GICD_SPENDSGIR + irq, sources);
                    }
                }
                moa_mmio::writel_relaxed(base + ISPENDR, self.pending & 0xffff_0000);
            } else {
                moa_mmio::writel_relaxed(base + ISPENDR, self.pending);
            }
            moa_mmio::writel_relaxed(base + ICENABLER, !self.enabled);
            moa_mmio::writel_relaxed(base + ISENABLER, self.enabled);
            if matches!(C::IRQCHIP, IrqchipConfig::GicV2 { .. }) {
                moa_mmio::writel_relaxed(cpu_interface::<C>() + 4, self.mask);
                moa_mmio::writel_relaxed(cpu_interface::<C>() + 8, self.binary_point);
                moa_mmio::writel_relaxed(cpu_interface::<C>(), self.control);
            } else {
                assert!(wait_bits(gic.sgi - usize::SZ_64K, 1 << 3, 0));
                asm!("msr icc_ctlr_el1, {:x}", "msr icc_pmr_el1, {:x}", "msr icc_bpr1_el1, {:x}",
                     "isb", "msr icc_igrpen1_el1, {}", "isb", in(reg) self.control,
                     in(reg) self.mask, in(reg) self.binary_point, in(reg) self.group1_enable,
                     options(nostack));
                if let Some(enabled) = self.group0_enable {
                    asm!("msr icc_igrpen0_el1, {}", "isb", in(reg) enabled, options(nostack));
                }
            }
            moa_barrier::system_complete();
        }
    }
}

pub(super) unsafe fn enabled<C: KernelConfig>(irq: usize) -> bool {
    unsafe {
        moa_mmio::readl_relaxed(distributor::<C>() + ISENABLER + (irq / 32) * 4) & (1 << (irq % 32))
            != 0
    }
}

/// 一组 SPI 的分发器快照。深睡会丢失分发器状态的核按 SPI 数量预分配。
#[derive(Debug)]
pub(crate) struct SpiBank {
    group: u32,
    enabled: u32,
    pending: u32,
    priorities: [u32; 8],
    config: [u32; 2],
    routes: [u64; 32],
}

pub(super) unsafe fn distributor_save<C: KernelConfig>(banks: &mut [SpiBank]) -> u32 {
    unsafe {
        let base = distributor::<C>();
        let count = C::IRQCHIP.irq_count() as usize;
        for (i, bank) in banks.iter_mut().enumerate() {
            let irq = (i + 1) * 32;
            bank.group = moa_mmio::readl_relaxed(base + IGROUPR + irq / 8);
            bank.enabled = moa_mmio::readl_relaxed(base + ISENABLER + irq / 8);
            bank.pending = moa_mmio::readl_relaxed(base + ISPENDR + irq / 8);
            bank.priorities =
                array::from_fn(|i| moa_mmio::readl_relaxed(base + IPRIORITYR + irq + i * 4));
            bank.config =
                array::from_fn(|i| moa_mmio::readl_relaxed(base + ICFGR + irq / 4 + i * 4));
            for j in 0..32.min(count - irq) {
                bank.routes[j] = if matches!(C::IRQCHIP, IrqchipConfig::GicV3 { .. }) {
                    moa_mmio::readq_relaxed(base + GICD_IROUTER + (irq + j) * 8)
                } else {
                    u64::from(moa_mmio::readb_relaxed(base + GICD_ITARGETSR + irq + j))
                };
            }
        }
        moa_mmio::readl_relaxed(base)
    }
}

pub(super) unsafe fn distributor_restore<C: KernelConfig>(banks: &[SpiBank], control: u32) {
    unsafe {
        let base = distributor::<C>();
        let count = C::IRQCHIP.irq_count() as usize;
        let groups = if matches!(C::IRQCHIP, IrqchipConfig::GicV3 { .. }) { 7 } else { 3 };
        moa_mmio::writel_relaxed(base, moa_mmio::readl_relaxed(base) & !groups);
        if matches!(C::IRQCHIP, IrqchipConfig::GicV3 { .. }) {
            assert!(wait_bits(base, 1 << 31, 0));
            moa_mmio::writel_relaxed(base, control & !groups);
            assert!(wait_bits(base, 1 << 31, 0));
        }
        for (i, bank) in banks.iter().enumerate() {
            let irq = (i + 1) * 32;
            moa_mmio::writel_relaxed(base + IGROUPR + irq / 8, bank.group);
            for (i, &p) in bank.priorities.iter().enumerate() {
                moa_mmio::writel_relaxed(base + IPRIORITYR + irq + i * 4, p);
            }
            for (i, &c) in bank.config.iter().enumerate() {
                moa_mmio::writel_relaxed(base + ICFGR + irq / 4 + i * 4, c);
            }
            for j in 0..32.min(count - irq) {
                if matches!(C::IRQCHIP, IrqchipConfig::GicV3 { .. }) {
                    moa_mmio::writeq_relaxed(base + GICD_IROUTER + (irq + j) * 8, bank.routes[j]);
                } else {
                    moa_mmio::writeb_relaxed(
                        base + GICD_ITARGETSR + irq + j,
                        bank.routes[j].truncate(),
                    );
                }
            }
            moa_mmio::writel_relaxed(base + ICENABLER + irq / 8, !bank.enabled);
            moa_mmio::writel_relaxed(base + ISPENDR + irq / 8, bank.pending);
            moa_mmio::writel_relaxed(base + ISENABLER + irq / 8, bank.enabled);
        }
        moa_barrier::system_complete();
        moa_mmio::writel_relaxed(base, control);
        if matches!(C::IRQCHIP, IrqchipConfig::GicV3 { .. }) {
            assert!(wait_bits(base, 1 << 31, 0));
        }
        moa_barrier::system_complete();
    }
}
