//! `GICv2` 分发器与 CPU 接口的启动初始化。
//!
//! 主核配置共享 SPI，每个核分别配置自己的 SGI、PPI 和 CPU 接口。
//! 全局初始化清空可配置的 SPI 目标，目标核登记硬件目标位后再写入板型路由。
//! 平台提供 `GICD_IGROUPR` 的中断分组、`GICC_BPR` 的抢占优先级分界，
//! 以及 `GICD_ICFGR1` 的 PPI 触发方式。

use core::sync::atomic::{AtomicU64, Ordering};

use moa_mmio::{readl_relaxed, writel, writel_relaxed};
use moa_sizes::Sizes;
use moa_sync::InitOnce;
use moa_uapi::{PhysAddr, PhysRange};

use super::dispatch::Irqchip;
use super::gic_common::{FIRST_SPI, MAX_GIC_IRQS};
use crate::config::{IrqTrigger, LoaderConfig, spi_routes};
use crate::drivers::dispatch::{MmioRanges, const_mmio_table};
use crate::mmap::phys_to_device_virt;

const UNREGISTERED_AFFINITY: u64 = u64::MAX;

const GIC_DIST_CTRL: usize = 0x000;
const GIC_DIST_CTR: usize = 0x004;
const GIC_DIST_ENABLE_SET: usize = 0x100;
const GIC_DIST_ENABLE_CLEAR: usize = 0x180;
const GIC_DIST_PENDING_CLEAR: usize = 0x280;
const GIC_DIST_ACTIVE_CLEAR: usize = 0x380;
const GIC_DIST_PRI: usize = 0x400;
const GIC_DIST_TARGET: usize = 0x800;
const GIC_DIST_CONFIG: usize = 0xc00;
const GIC_DIST_SGI_PENDING_CLEAR: usize = 0xf10;

const GICD_ENABLE: u32 = 1;
const GICD_TYPER_LINES_MASK: u32 = 0x1f;
const GICD_TYPER_CPU_NUMBER_MASK: u32 = 0xe0;
const GICD_INT_DEF_PRI_X4: u32 = 0xa0a0_a0a0;
const GICD_INT_EN_SET_SGI: u32 = 0x0000_ffff;
const GICD_INT_EN_CLR_PPI: u32 = 0xffff_0000;

const GIC_CPU_CTRL: usize = 0x000;
const GIC_CPU_PRIMASK: usize = 0x004;
const GIC_CPU_ACTIVEPRIO: usize = 0x0d0;
const GIC_CPU_IDENT: usize = 0x0fc;

const GICC_ENABLE: u32 = 1;
const GICC_INT_PRI_THRESHOLD: u32 = 0xf0;
const GICC_DIS_BYPASS_MASK: u32 = 0x1e0;
const GICC_IIDR_ARCH_SHIFT: u32 = 16;
const GICC_IIDR_ARCH_MASK: u32 = 0xf << GICC_IIDR_ARCH_SHIFT;
const GICC_IIDR_MASK: u32 = 0x00ff_0fff;
const GICC_IIDR_GICV2: u32 = 0x0002_043b;

/// `GICv2` 分发器和 CPU 接口的物理寄存器布局。
#[derive(Clone, Copy, Debug)]
pub struct GicV2Config {
    distributor: PhysAddr,
    cpu_interface: PhysAddr,
}

impl GicV2Config {
    /// `GICD_ITARGETSR` 为每条 SPI 提供的 CPU 目标位数。
    pub(crate) const MAX_CPUS: usize = u8::BITS as usize;

    /// 以 4 KiB 的 `GICD` 和 8 KiB 的 `GICC` 窗口基址构造配置。
    pub const fn new(distributor: PhysAddr, cpu_interface: PhysAddr) -> Self {
        Self { distributor, cpu_interface }
    }
}

#[derive(Clone, Copy, Debug)]
struct Registers {
    dist: usize,
    cpu: usize,
    irqs: usize,
}

/// 加载器的 `GICv2` 运行状态。
pub(super) struct GicV2 {
    regs: InitOnce<Registers>,
    // 下标为 GICD_ITARGETSR 中硬件目标位的位置，值为该核的 MPIDR affinity。
    affinities: [AtomicU64; GicV2Config::MAX_CPUS],
    // 各核登记完毕后，按逻辑核号整理供内核发送 SGI 的目标掩码。
    targets: InitOnce<[u8; GicV2Config::MAX_CPUS]>,
}

impl GicV2 {
    fn target_mask(&self, affinity: u64) -> u8 {
        let bit =
            self.affinities.iter().position(|cpu| cpu.load(Ordering::Relaxed) == affinity).unwrap();
        1 << bit
    }
}

impl const MmioRanges<GicV2Config> for GicV2 {
    fn mmio_ranges(config: &GicV2Config) -> &[PhysRange] {
        let distributor = PhysRange::from(config.distributor, u64::SZ_4K);
        let cpu_interface = PhysRange::from(config.cpu_interface, u64::SZ_8K);
        const_mmio_table(&[&[distributor, cpu_interface]])
    }
}

impl Irqchip for GicV2 {
    type Config = GicV2Config;

    /// 配置分发器，清空可配置的 SPI 目标，并保持 SPI 禁用。
    ///
    /// # Safety
    /// 两个 MMIO 基址须分别指向具备有效 Device 映射的 GICD 和 GICC。
    /// 要配置的中断须对加载器当前安全状态可见。
    /// 须从启动核调用一次，调用期间须独占控制器并屏蔽本地 IRQ。
    /// 板级串口须已初始化。
    unsafe fn init_global<C: LoaderConfig>(&self, config: &Self::Config) {
        let GicV2Config { distributor, cpu_interface } = *config;
        // SAFETY: 调用方保证寄存器映射有效，并独占控制器。
        let (version, irqs) = unsafe {
            let dist = phys_to_device_virt(distributor);
            let cpu = phys_to_device_virt(cpu_interface);

            // GICD_CTLR 写零，暂停分发器转发，再统一写入共享中断的配置。
            writel_relaxed(dist + GIC_DIST_CTRL, 0);

            // ITLinesNumber 给出 32 路寄存器组数量减一。有效 INTID 最高为 1019。
            let typer = readl_relaxed(dist + GIC_DIST_CTR);
            let irqs = ((((typer & GICD_TYPER_LINES_MASK) + 1) as usize) * 32).min(MAX_GIC_IRQS);

            // ITARGETSR 每个 32 位寄存器覆盖四条 SPI，写零清除所有可配置目标。
            // 目标核登记后，init_spi_routes 按板型配置逐条写入路由。
            for intid in (FIRST_SPI..irqs).step_by(4) {
                writel_relaxed(dist + GIC_DIST_TARGET + intid, 0);
            }

            gic_dist_config(dist, irqs);

            // writel 的写前屏障保证上面的 SPI 配置先于 GICD_CTLR 的使能写入。
            writel(dist + GIC_DIST_CTRL, GICD_ENABLE);
            self.regs.set(Registers { dist, cpu, irqs });
            let iidr = readl_relaxed(cpu + GIC_CPU_IDENT);
            let version = (iidr & GICC_IIDR_ARCH_MASK) >> GICC_IIDR_ARCH_SHIFT;
            (version, irqs)
        };
        println!(
            "GICv{version}: GICD={:#018x}, GICC={:#018x}, SPIs={}",
            distributor.value(),
            cpu_interface.value(),
            irqs - FIRST_SPI
        );
    }

    /// 配置本核接口和优先级，启用 SGI，并记录硬件目标位。
    ///
    /// # Safety
    /// 全局初始化须已完成并对本核可见。须在本核 IRQ 屏蔽时调用，
    /// `mpidr_affinity` 须是当前核的 affinity。
    unsafe fn init_cpu<C: LoaderConfig>(&self, _: &Self::Config, mpidr_affinity: u64) {
        // SAFETY: 全局初始化已发布基址，本核访问银行化的分发器和 CPU 接口寄存器。
        unsafe {
            let &Registers { dist, cpu, .. } = self.regs.get_ref();

            // ITARGETSR0–7 在各核读取的是本核的目标位。按位号登记 MPIDR affinity，
            // 将板型用的 affinity 转为 SPI 路由需要的硬件掩码。
            let target = cpu_target_mask(dist);
            self.affinities[target.trailing_zeros() as usize]
                .store(mpidr_affinity, Ordering::Relaxed);

            gic_cpu_config(dist);

            // 由 GICC_IIDR 识别 v2 CPU 接口，再将 APR0–3 清零以复位活动优先级。
            if readl_relaxed(cpu + GIC_CPU_IDENT) & GICC_IIDR_MASK == GICC_IIDR_GICV2 {
                for offset in (0..16).step_by(4) {
                    writel_relaxed(cpu + GIC_CPU_ACTIVEPRIO + offset, 0);
                }
            }

            // GICC_PMR 只允许数值小于 0xf0 的优先级通过，默认值 0xa0 可以通过。
            writel_relaxed(cpu + GIC_CPU_PRIMASK, GICC_INT_PRI_THRESHOLD);
            // GICC_CTLR 仅保留已有的 bypass 禁用位并置使能位。
            // EOImode 清零后，写 GICC_EOIR 同时降低运行优先级和清除该中断的 active。
            let bypass = readl_relaxed(cpu + GIC_CPU_CTRL) & GICC_DIS_BYPASS_MASK;
            writel(cpu + GIC_CPU_CTRL, bypass | GICC_ENABLE);
        }
    }

    /// 设置 SPI 的目标和触发方式，保持中断禁用。
    ///
    /// # Panics
    /// SPI 编号超出硬件范围，或目标 affinity 尚未登记时触发。
    ///
    /// # Safety
    /// 全局初始化须已完成，已登记的本核初始化结果须对调用核可见。
    /// 调用期间须独占 Distributor，板级串口须保持可用。
    unsafe fn init_spi_routes<C: LoaderConfig>(&self) {
        let mut targets = [0; GicV2Config::MAX_CPUS];
        for (target, cpu) in targets.iter_mut().zip(C::CPU_MAP) {
            *target = self.target_mask(cpu.mpidr_affinity());
        }
        // SAFETY: 主核已观察到所有核的登记，且尚未交接启动数据。
        unsafe { self.targets.set(targets) };
        let mut routes = spi_routes::<C>().peekable();
        if routes.peek().is_none() {
            return;
        }
        print!("SPI routes:");
        // SAFETY: 全局初始化已发布寄存器基址和中断范围。
        let &Registers { dist, irqs, .. } = unsafe { self.regs.get_ref() };
        for (cpuid, route) in routes {
            let intid = route.intid as usize;
            assert!(intid < irqs, "GICv2 does not implement SPI {intid}");
            let affinity = C::CPU_MAP[cpuid].mpidr_affinity();
            let target_mask = targets[cpuid];

            // SAFETY: 分发器映射有效，调用方独占寄存器访问，且 INTID 已校验。
            unsafe {
                // 更新目标 SPI 所占的一个字节，保留同一寄存器中的其他三条路由。
                let target_reg = dist + GIC_DIST_TARGET + (intid & !3);
                let target_shift = (intid % 4) * 8;
                let targets = readl_relaxed(target_reg) & !(0xff << target_shift);
                writel_relaxed(target_reg, targets | (u32::from(target_mask) << target_shift));

                // 每个 ICFGR 管 16 条中断。该 SPI 的触发位写零为电平，写一为边沿。
                let config_reg = dist + GIC_DIST_CONFIG + (intid / 16) * 4;
                let edge_bit = 2 << ((intid % 16) * 2);
                let config = readl_relaxed(config_reg) & !edge_bit;
                let trigger = match route.trigger {
                    IrqTrigger::Level => 0,
                    IrqTrigger::Edge => edge_bit,
                };
                writel_relaxed(config_reg, config | trigger);
            }
            print!(
                "\n  SPI {intid}: affinity={affinity:#010x}, target-mask={target_mask:#04x}, trigger={:?}",
                route.trigger
            );
        }
        println!();
    }

    fn init_boot_data<C: LoaderConfig>(&self) -> &[u8] {
        // SAFETY: 掩码表由主核在交接前填好，所有尾表写入期间保持只读。
        let targets = unsafe { self.targets.get_ref() };
        &targets[..C::CPU_MAP.len()]
    }
}

pub(super) static GIC: GicV2 = GicV2 {
    regs: InitOnce::uninit(),
    affinities: [const { AtomicU64::new(UNREGISTERED_AFFINITY) }; GicV2Config::MAX_CPUS],
    targets: InitOnce::new([0; GicV2Config::MAX_CPUS]),
};

/// 从银行化的 ITARGETSR 读取当前核的硬件目标位。
///
/// # Safety
/// `dist` 须为当前控制器有效的 Device 虚拟基址。
unsafe fn cpu_target_mask(dist: usize) -> u8 {
    // SAFETY: 调用方保证 GICD 已映射，所访问寄存器均为 32 位对齐。
    unsafe {
        for offset in (0..FIRST_SPI).step_by(4) {
            let [a, b, c, d] = readl_relaxed(dist + GIC_DIST_TARGET + offset).to_le_bytes();
            let mask = a | b | c | d;
            if mask != 0 {
                assert!(mask.is_power_of_two(), "invalid GICv2 local CPU target mask {mask:#x}");
                return mask;
            }
        }

        // 只有一个 CPU 接口时，ITARGETSR 可以读零，SPI 目标固定为该接口。
        assert_eq!(
            readl_relaxed(dist + GIC_DIST_CTR) & GICD_TYPER_CPU_NUMBER_MASK,
            0,
            "GICv2 local CPU target mask is missing"
        );
        1
    }
}

/// 配置 SPI 的默认触发方式和优先级，清除启动前遗留的中断状态。
///
/// # Safety
/// `dist` 须为有效的 GICD Device 虚拟基址，`irqs` 须为该控制器的有效 INTID 上界。
/// 调用期间须独占分发器，且分发器须处于关闭状态。
unsafe fn gic_dist_config(dist: usize, irqs: usize) {
    // SAFETY: 调用方保证分发器映射、INTID 范围和独占访问。
    unsafe {
        // ICFGR 每条中断占两位，清除高位选择电平触发，输入高电平时有效。
        for intid in (FIRST_SPI..irqs).step_by(16) {
            writel_relaxed(dist + GIC_DIST_CONFIG + intid / 4, 0);
        }

        // IPRIORITYR 每个 32 位寄存器覆盖四条 SPI，分别写入默认优先级 0xa0。
        for intid in (FIRST_SPI..irqs).step_by(4) {
            writel_relaxed(dist + GIC_DIST_PRI + intid, GICD_INT_DEF_PRI_X4);
        }

        // ICACTIVER、ICENABLER、ICPENDR 写一清除，每组覆盖 32 条 SPI。
        // 依次清 active、禁用、清 pending。电平输入若保持有效，可重新挂起。
        for intid in (FIRST_SPI..irqs).step_by(32) {
            writel_relaxed(dist + GIC_DIST_ACTIVE_CLEAR + intid / 8, u32::MAX);
            writel_relaxed(dist + GIC_DIST_ENABLE_CLEAR + intid / 8, u32::MAX);
            writel_relaxed(dist + GIC_DIST_PENDING_CLEAR + intid / 8, u32::MAX);
        }
    }
}

/// 通过分发器的银行化寄存器配置本核的 SGI 和 PPI。
///
/// # Safety
/// `dist` 须为有效的 GICD Device 虚拟基址。调用期间本核须屏蔽 IRQ，
/// 并独占本核的 SGI 和 PPI 配置。
unsafe fn gic_cpu_config(dist: usize) {
    // SAFETY: 调用方保证分发器映射和本核寄存器的独占访问。
    unsafe {
        // 银行化的组 0 寄存器低 16 位对应 SGI，高 16 位对应 PPI。
        // 清除两类中断的 active，禁用 PPI 并清除其 pending。
        writel_relaxed(dist + GIC_DIST_ACTIVE_CLEAR, u32::MAX);
        writel_relaxed(dist + GIC_DIST_ENABLE_CLEAR, GICD_INT_EN_CLR_PPI);
        writel_relaxed(dist + GIC_DIST_PENDING_CLEAR, GICD_INT_EN_CLR_PPI);

        // CPENDSGIR 每条 SGI 有一个来源字节。写 0xff 清除所有来源核的 pending，
        // 再通过 ISENABLER 启用 SGI 0 至 15。
        for offset in (0..16).step_by(4) {
            writel_relaxed(dist + GIC_DIST_SGI_PENDING_CLEAR + offset, u32::MAX);
        }
        writel_relaxed(dist + GIC_DIST_ENABLE_SET, GICD_INT_EN_SET_SGI);

        // 给本核的 SGI 和 PPI 设置默认优先级 0xa0。
        for intid in (0..FIRST_SPI).step_by(4) {
            writel_relaxed(dist + GIC_DIST_PRI + intid, GICD_INT_DEF_PRI_X4);
        }
    }
}
