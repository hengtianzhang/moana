//! `GICv3` 分发器、重分发器和系统寄存器 CPU 接口的启动初始化。
//!
//! 启动核配置常规 SPI。每个核按逻辑编号取出重分发器并校验 affinity，
//! 再配置本核的 SGI、PPI 和 Group 1 CPU 接口。

use moa_barrier::cpu_relax;
use moa_boot::{FIRST_SPI, GicV3Config, MAX_GIC_IRQS, MmioRanges};
use moa_mmio::{readl_relaxed, readq_relaxed, writel, writel_relaxed, writeq_relaxed};
use moa_sizes::Sizes;
use moa_sync::InitOnce;
use moa_uapi::PhysRange;

use crate::config::{IrqTrigger, LoaderConfig, spi_routes};
use crate::cpus::this_affinity;
use crate::drivers::irqchip::dispatch::Irqchip;
use crate::mmap::{phys_ranges, phys_to_device_virt};

const GICD_CTLR: usize = 0x0000;
pub(super) const GICD_TYPER: usize = 0x0004;
const GICD_IGROUPR: usize = 0x0080;
const GICD_ICENABLER: usize = 0x0180;
const GICD_ICPENDR: usize = 0x0280;
const GICD_ICACTIVER: usize = 0x0380;
const GICD_IPRIORITYR: usize = 0x0400;
const GICD_ICFGR: usize = 0x0c00;
const GICD_IROUTER: usize = 0x6000;
const GICD_PIDR2: usize = 0xffe8;

const GICD_CTLR_RWP: u32 = 1 << 31;
const GICD_CTLR_ARE_NS: u32 = 1 << 4;
const GICD_CTLR_ENABLE_G1A: u32 = 1 << 1;
const GICD_CTLR_ENABLE_G1: u32 = 1;
const GICD_CTLR_DS: u32 = 1 << 6;
const GICD_CTLR_ARE_NS_SECURE_VIEW: u32 = 1 << 5;
const GICD_TYPER_RSS: u32 = 1 << 26;
const GICD_TYPER_LINES_MASK: u32 = 0x1f;
const GIC_PIDR2_ARCH_SHIFT: u32 = 4;
const GIC_PIDR2_ARCH_MASK: u32 = 0xf0;
const GIC_PIDR2_ARCH_GICV3: u32 = 0x30;
const GIC_PIDR2_ARCH_GICV4: u32 = 0x40;

pub(super) const GICR_CTLR: usize = 0x0000;
pub(super) const GICR_TYPER: usize = 0x0008;
const GICR_WAKER: usize = 0x0014;
const GICR_PIDR2: usize = 0xffe8;
const GICR_SGI_BASE: usize = usize::SZ_64K;

const GICR_IGROUPR0: usize = 0x0080;
const GICR_ISENABLER0: usize = 0x0100;
const GICR_ICENABLER0: usize = 0x0180;
const GICR_ICPENDR0: usize = 0x0280;
const GICR_ICACTIVER0: usize = 0x0380;
const GICR_IPRIORITYR: usize = 0x0400;
const GICR_ICFGR1: usize = 0x0c04;

pub(super) const GICR_CTLR_RWP: u32 = 1 << 3;
const GICR_WAKER_PROCESSOR_SLEEP: u32 = 1 << 1;
const GICR_WAKER_CHILDREN_ASLEEP: u32 = 1 << 2;

const GIC_INT_DEF_PRI_X4: u32 = 0xa0a0_a0a0;
const GIC_INT_EN_SET_SGI: u32 = 0x0000_ffff;
const GIC_INT_EN_CLR_PPI: u32 = 0xffff_0000;

const MPIDR_AFF0_RS_MASK: u64 = 0xf0;
const REGISTER_WAIT_SPINS: usize = 1_000_000;

#[derive(Clone, Copy, Debug)]
struct Distributor {
    base: usize,
    irqs: usize,
}

/// 加载器的 `GICv3` 运行状态。
pub(crate) struct GicV3 {
    dist: InitOnce<Distributor>,
}

const impl MmioRanges<GicV3Config> for GicV3 {
    fn mmio_ranges(config: &GicV3Config) -> &[PhysRange] {
        GicV3Config::mmio_ranges(config)
    }
}

impl Irqchip for GicV3 {
    type Config = GicV3Config;

    /// 初始化分发器的 Group 1 与 affinity routing，禁用所有 SPI。
    ///
    /// # Safety
    /// GICD 须已有有效的 Device 映射，调用者须处于非安全状态或单安全状态平台。
    /// 须由启动核在屏蔽本地 IRQ 时独占调用一次。
    /// 板级串口须已初始化。
    unsafe fn init_global<C: LoaderConfig>(&self, config: &Self::Config) -> u32 {
        let distributor = config.distributor();
        // SAFETY: 调用方保证寄存器映射有效，对分发器有独占访问权。
        let (arch, irq_count) = unsafe {
            let dist = phys_to_device_virt(distributor);
            let arch = readl_relaxed(dist + GICD_PIDR2) & GIC_PIDR2_ARCH_MASK;
            assert!(
                arch == GIC_PIDR2_ARCH_GICV3 || arch == GIC_PIDR2_ARCH_GICV4,
                "GICv3: unsupported distributor architecture {arch:#x}"
            );

            let control = if const { C::CPU_CAP.has_erratum_rk3399_gic } {
                readl_relaxed(dist + GICD_CTLR)
                    & (GICD_CTLR_DS | GICD_CTLR_ARE_NS | GICD_CTLR_ARE_NS_SECURE_VIEW)
            } else {
                0
            };

            // 关闭当前安全状态可见的中断组。RWP 清零后再修改共享中断配置。
            writel_relaxed(dist + GICD_CTLR, control);
            wait_clear(dist + GICD_CTLR, GICD_CTLR_RWP, "GICD_CTLR.RWP");

            let enable_group1 = if const { C::CPU_CAP.has_erratum_rk3399_gic } {
                rk3399_group1_control(dist, control)
            } else {
                GICD_CTLR_ARE_NS | GICD_CTLR_ENABLE_G1A | GICD_CTLR_ENABLE_G1
            };

            // ITLinesNumber 按 32 条中断计数，常规 INTID 的上限为 1019。
            let typer = readl_relaxed(dist + GICD_TYPER);
            let irq_count = (((typer & GICD_TYPER_LINES_MASK) + 1) * 32).min(MAX_GIC_IRQS);
            let irqs = irq_count as usize;
            assert!(
                !const { needs_rss::<C>() } || typer & GICD_TYPER_RSS != 0,
                "GICv3: topology requires RSS but distributor does not support it"
            );
            gic_dist_config(dist, irqs);
            wait_clear(dist + GICD_CTLR, GICD_CTLR_RWP, "GICD_CTLR.RWP");

            // 启用 Group 1 和亲和路由，板型稍后逐条设置 SPI 路由。
            writel(dist + GICD_CTLR, enable_group1);
            wait_clear(dist + GICD_CTLR, GICD_CTLR_RWP, "GICD_CTLR.RWP");
            self.dist.set(Distributor { base: dist, irqs });
            (arch, irq_count)
        };
        let version = arch >> GIC_PIDR2_ARCH_SHIFT;
        println!(
            "GICv{version}: GICD={:#018x}, SPIs={}",
            distributor.value(),
            irq_count as usize - FIRST_SPI
        );
        phys_ranges("GICR", config.redistributors());
        irq_count
    }

    /// 校验并唤醒本核重分发器，配置本地中断和系统寄存器接口。
    ///
    /// # Safety
    /// 全局初始化须已完成并对本核可见。GICR 窗口须已有有效的 Device 映射，
    /// EL1 须可访问 GIC 系统寄存器。调用时本核 IRQ 须屏蔽，`cpuid` 须属于本核。
    /// 若 `GICR_WAKER` 由固件管理，固件须已唤醒本核的重分发器。
    unsafe fn init_cpu<C: LoaderConfig>(&self, config: &Self::Config, cpuid: usize) {
        let physical = config.redistributors()[cpuid].start;
        let mpidr = this_affinity();
        // GICR_TYPER.Affinity_Value 将 MPIDR 的 Aff3 放在连续编码的最高字节。
        let affinity = (((mpidr >> 32) & 0xff) << 24) | (mpidr & 0x00ff_ffff);
        // SAFETY: 调用方保证 GICR 已映射。本核验证归属后才写寄存器。
        unsafe {
            let rdist = phys_to_device_virt(physical);
            let arch = readl_relaxed(rdist + GICR_PIDR2) & GIC_PIDR2_ARCH_MASK;
            assert!(
                matches!(arch, GIC_PIDR2_ARCH_GICV3 | GIC_PIDR2_ARCH_GICV4),
                "GICv3: invalid redistributor for CPU{cpuid} at {:#x}",
                physical.value()
            );
            assert_eq!(
                readq_relaxed(rdist + GICR_TYPER) >> 32,
                affinity,
                "GICv3: redistributor affinity mismatch for CPU{cpuid} at {:#x}",
                physical.value()
            );
            wake_rdist(rdist);
            rdist_init(rdist);
            cpu_interface_init(const { needs_rss::<C>() });
        }
    }

    /// 将板型指定的 affinity 和触发方式写入分发器，各条 SPI 保持禁用。
    ///
    /// # Safety
    /// 全局初始化须已完成并对调用核可见，调用期间须独占分发器。
    /// 板级串口须保持可用。
    unsafe fn init_spi_routes<C: LoaderConfig>(&self) {
        let mut routes = spi_routes::<C>().peekable();
        if routes.peek().is_none() {
            return;
        }
        print!("SPI routes:");
        // SAFETY: 全局初始化已发布分发器基址和中断范围。
        let &Distributor { base, irqs } = unsafe { self.dist.get_ref() };
        for (cpuid, route) in routes {
            let intid = route.intid as usize;
            assert!(intid < irqs, "GICv3 does not implement SPI {intid}");
            let affinity = C::CPU_MAP[cpuid].mpidr_affinity();

            // SAFETY: 分发器映射有效，调用方独占寄存器访问，且 INTID 已校验。
            unsafe {
                // IRM 保持为零，按 Aff3 至 Aff0 精确投递到配置中指定的一个核。
                writeq_relaxed(base + GICD_IROUTER + intid * 8, affinity);

                // ICFGR 每条 SPI 的高位控制触发，写零为电平，写一为边沿。
                let config_reg = base + GICD_ICFGR + (intid / 16) * 4;
                let edge_bit = 2 << ((intid % 16) * 2);
                let config = readl_relaxed(config_reg) & !edge_bit;
                let trigger = match route.trigger {
                    IrqTrigger::Level => 0,
                    IrqTrigger::Edge => edge_bit,
                };
                writel_relaxed(config_reg, config | trigger);
            }
            print!("\n  SPI {intid}: affinity={affinity:#010x}, trigger={:?}", route.trigger);
        }
        println!();
    }
}

pub(crate) static GIC: GicV3 = GicV3 { dist: InitOnce::uninit() };

/// # Safety
/// 分发器须已映射并由本核独占，所有中断组均已关闭。本核须能访问 CPU 接口。
#[inline(always)]
unsafe fn rk3399_group1_control(dist: usize, control: u32) -> u32 {
    let mut control = control;
    // SAFETY: 调用方保证中断组已关闭、本核屏蔽 IRQ 且可以访问寄存器。
    unsafe {
        if control & GICD_CTLR_DS == 0 && group0_accessible() {
            writel_relaxed(dist + GICD_CTLR, control | GICD_CTLR_DS);
            wait_clear(dist + GICD_CTLR, GICD_CTLR_RWP, "GICD_CTLR.RWP");
            control = readl_relaxed(dist + GICD_CTLR);
        }
    }
    let ds = control & GICD_CTLR_DS != 0;
    println!("RK3399: GICD_CTLR.DS={}", u8::from(ds));
    if ds {
        GICD_CTLR_DS | GICD_CTLR_ARE_NS | GICD_CTLR_ENABLE_G1A | GICD_CTLR_ENABLE_G1
    } else {
        // 双安全状态下，RK3399 的 MMIO 暴露安全视图。
        // bit 4 是 ARE_S，bit 5 才是 ARE_NS。bit 1 启用非安全 Group 1。
        (control & GICD_CTLR_ARE_NS) | GICD_CTLR_ARE_NS_SECURE_VIEW | GICD_CTLR_ENABLE_G1A
    }
}

const fn needs_rss<C: LoaderConfig>() -> bool {
    // SGI 的目标列表有 16 位。Aff0 高半字节非零时，需要用 RSS 选择目标范围。
    let mut cpus = C::CPU_MAP;
    while let Some((cpu, remaining)) = cpus.split_first() {
        if cpu.mpidr_affinity() & MPIDR_AFF0_RS_MASK != 0 {
            return true;
        }
        cpus = remaining;
    }
    false
}

/// 等待设备完成寄存器状态切换。
///
/// # Safety
/// `addr` 须指向一个可读的 32 位设备寄存器，调用期间映射须保持有效。
unsafe fn wait_clear(addr: usize, mask: u32, name: &str) {
    for _ in 0..REGISTER_WAIT_SPINS {
        // SAFETY: 调用方保证寄存器可读。
        if unsafe { readl_relaxed(addr) } & mask == 0 {
            return;
        }
        cpu_relax();
    }
    panic!("GICv3: timed out waiting for {name} to clear");
}

/// 给常规 SPI 设置分组、默认触发方式和优先级，并清除遗留状态。
///
/// # Safety
/// `dist` 须为有效的 GICD Device 虚拟基址，`irqs` 须为常规 INTID 的排他上界。
/// 分发器须处于关闭状态，调用期间须独占访问。
unsafe fn gic_dist_config(dist: usize, irqs: usize) {
    // SAFETY: 调用方保证映射、INTID 范围以及对分发器的独占访问。
    unsafe {
        // IGROUPR 每位写一选择 Group 1。禁用 SPI，并清除其 active 和 pending。
        for intid in (FIRST_SPI..irqs).step_by(32) {
            writel_relaxed(dist + GICD_IGROUPR + intid / 8, u32::MAX);
            writel_relaxed(dist + GICD_ICENABLER + intid / 8, u32::MAX);
            writel_relaxed(dist + GICD_ICACTIVER + intid / 8, u32::MAX);
            writel_relaxed(dist + GICD_ICPENDR + intid / 8, u32::MAX);
        }

        // ICFGR 每个寄存器覆盖 16 条中断。触发位清零时采用电平触发。
        for intid in (FIRST_SPI..irqs).step_by(16) {
            writel_relaxed(dist + GICD_ICFGR + intid / 4, 0);
        }

        // IPRIORITYR 每个寄存器覆盖四条中断，分别写入默认优先级 0xa0。
        for intid in (FIRST_SPI..irqs).step_by(4) {
            writel_relaxed(dist + GICD_IPRIORITYR + intid, GIC_INT_DEF_PRI_X4);
        }
    }
}

/// 唤醒本核的重分发器。
///
/// # Safety
/// `rdist` 须是本核重分发器有效的 Device 虚拟基址，调用期间须独占本核重分发器。
unsafe fn wake_rdist(rdist: usize) {
    // SAFETY: 调用方保证本核 GICR 地址有效，且本核独占其寄存器。
    unsafe {
        // 清 ProcessorSleep 发起唤醒，ChildrenAsleep 清零后接口才可以接收中断。
        let addr = rdist + GICR_WAKER;
        let waker = readl_relaxed(addr) & !GICR_WAKER_PROCESSOR_SLEEP;
        writel_relaxed(addr, waker);
        wait_clear(addr, GICR_WAKER_CHILDREN_ASLEEP, "GICR_WAKER.ChildrenAsleep");
    }
}

/// 配置本核重分发器 SGI 帧中的本地中断。
///
/// # Safety
/// 本核重分发器的 RD 和 SGI 帧须已映射并唤醒，调用期间须独占其寄存器并屏蔽 IRQ。
unsafe fn rdist_init(rdist: usize) {
    // SAFETY: 调用方保证本核 GICR 帧有效、已唤醒且由本核独占。
    unsafe {
        let sgi = rdist + GICR_SGI_BASE;
        // 本核 SGI 和 PPI 归入 Group 1，清除 active 与 pending，禁用 PPI。
        writel_relaxed(sgi + GICR_IGROUPR0, u32::MAX);
        writel_relaxed(sgi + GICR_ICACTIVER0, u32::MAX);
        writel_relaxed(sgi + GICR_ICENABLER0, GIC_INT_EN_CLR_PPI);
        writel_relaxed(sgi + GICR_ICPENDR0, u32::MAX);

        // 启用 SGI 0–15，将支持配置的 PPI 设为电平触发，再统一设置优先级 0xa0。
        writel_relaxed(sgi + GICR_ISENABLER0, GIC_INT_EN_SET_SGI);
        writel_relaxed(sgi + GICR_ICFGR1, 0);
        for intid in (0..FIRST_SPI).step_by(4) {
            writel_relaxed(sgi + GICR_IPRIORITYR + intid, GIC_INT_DEF_PRI_X4);
        }
        wait_clear(rdist + GICR_CTLR, GICR_CTLR_RWP, "GICR_CTLR.RWP");
    }
}

/// 开放本核的 `GICv3` 系统寄存器接口。
///
/// # Safety
/// 本核须在 EL1，EL2 或固件须允许开启 GIC 系统寄存器。调用时本核 IRQ 须屏蔽。
#[inline(always)]
unsafe fn enable_system_registers() {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::arch::asm;

            use moa_barrier::context_sync;

            const ICC_SRE_EL1_SRE: u64 = 1;

            // SAFETY: 调用方保证 EL1 的 GIC 系统寄存器访问权限和本核 IRQ 屏蔽。
            unsafe {
                // SRE 已开启时直接沿用。启用时保留 DIB 和 DFB 的原值。
                let mut sre: u64;
                asm!("mrs {sre}, icc_sre_el1", sre = out(reg) sre, options(nomem, nostack, preserves_flags));
                if sre & ICC_SRE_EL1_SRE == 0 {
                    asm!(
                        "msr icc_sre_el1, {sre}",
                        sre = in(reg) sre | ICC_SRE_EL1_SRE,
                        options(nomem, nostack, preserves_flags),
                    );
                    context_sync();
                    asm!("mrs {sre}, icc_sre_el1", sre = out(reg) sre, options(nomem, nostack, preserves_flags));
                    assert!(sre & ICC_SRE_EL1_SRE != 0, "GICv3: ICC_SRE_EL1.SRE is unavailable");
                }
            }
        },
        _ => unreachable!("GICv3 CPU interface requires an AArch64 bare-metal softfloat target"),
    }
}

/// 按 Linux 的方式探测 Group 0 是否由当前异常级控制。
///
/// # Safety
/// 本核须能开启 GIC 系统寄存器接口，并在探测期间屏蔽 IRQ 和 FIQ。
#[inline(always)]
unsafe fn group0_accessible() -> bool {
    // SAFETY: 调用方保证本核可以开启系统寄存器接口。
    unsafe { enable_system_registers() };
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            let control: u64;
            let readback: u64;
            // SAFETY: 探测期间本核屏蔽中断，探测结束后立即还原 PMR。
            unsafe {
                core::arch::asm!("mrs {}, icc_ctlr_el1", out(reg) control, options(nomem, nostack, preserves_flags));
                // PRIbits 编码为位数减一。选择最低的可写位。
                let priority = 1_u64 << (7 - ((control >> 8) & 7));
                core::arch::asm!(
                    "mrs {saved}, icc_pmr_el1",
                    "msr icc_pmr_el1, {priority}",
                    "isb",
                    "mrs {readback}, icc_pmr_el1",
                    "msr icc_pmr_el1, {saved}",
                    "isb",
                    priority = in(reg) priority,
                    saved = out(reg) _,
                    readback = out(reg) readback,
                    options(nomem, nostack, preserves_flags),
                );
            }
            // EL3 管理 Group 0 时，非安全 PMR 视图会丢弃这一位。
            readback != 0
        },
        _ => unreachable!("GICv3 CPU interface requires an AArch64 bare-metal softfloat target"),
    }
}

/// 设置并启用本核的 Group 1 CPU 接口。
/// # Safety
/// 本核须在 EL1，EL2 或固件须已开放 GIC 系统寄存器访问。调用时本核 IRQ 须屏蔽。
unsafe fn cpu_interface_init(needs_rss: bool) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::arch::asm;

            use moa_barrier::context_sync;

            const ICC_PMR_DEFAULT: u64 = 0xf0;
            const ICC_CTLR_EOIMODE: u64 = 1 << 1;
            const ICC_CTLR_RSS: u64 = 1 << 18;
            const ICC_IGRPEN1_ENABLE: u64 = 1;

            // SAFETY: 调用方保证 EL1 的 GIC 系统寄存器访问权限和本核 IRQ 屏蔽。
            unsafe {
                enable_system_registers();

                // PMR 放行数值小于 0xf0 的优先级，BPR1 设为硬件允许的最小分界点。
                asm!(
                    "msr icc_pmr_el1, {pmr}",
                    "msr icc_bpr1_el1, xzr",
                    pmr = in(reg) ICC_PMR_DEFAULT,
                    options(nomem, nostack, preserves_flags),
                );

                let ctlr: u64;
                asm!("mrs {ctlr}, icc_ctlr_el1", ctlr = out(reg) ctlr, options(nomem, nostack, preserves_flags));
                assert!(
                    !needs_rss || ctlr & ICC_CTLR_RSS != 0,
                    "GICv3: topology requires RSS but CPU interface does not support it"
                );

                // 将降优先级和去激活分开。
                asm!(
                    "msr icc_ctlr_el1, {ctlr}",
                    ctlr = in(reg) ctlr | ICC_CTLR_EOIMODE,
                    options(nomem, nostack, preserves_flags),
                );
                context_sync();

                // 接口配置完成后，打开本核的 Group 1 中断接收。
                asm!(
                    "msr icc_igrpen1_el1, {enable}",
                    enable = in(reg) ICC_IGRPEN1_ENABLE,
                    options(nomem, nostack, preserves_flags),
                );
                context_sync();
            }
        },
        _ => {
            let _ = needs_rss;
            unreachable!("GICv3 CPU interface requires an AArch64 bare-metal softfloat target");
        },
    }
}
