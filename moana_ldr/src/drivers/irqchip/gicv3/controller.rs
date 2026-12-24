//! Boot initialization of the `GICv3` distributor, redistributor and system register CPU interface.
//!
//! The boot core configures ordinary SPIs. Each core locates its redistributor by logical ID,
//! checks affinity and configures its SGIs, PPIs and Group 1 CPU interface.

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

/// Loader's `GICv3` runtime state.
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

    /// Initialize distributor Group 1 and affinity routing with all SPIs disabled.
    ///
    /// # Safety
    ///
    /// The GICD must have a valid Device mapping. The caller must be Non-secure or run on a
    /// single-security-state platform.
    /// Must be called exactly once by the boot core when masking local IRQs, during exclusive
    /// access.
    /// The board-level UART must be initialized.
    unsafe fn init_global<C: LoaderConfig>(&self, config: &Self::Config) -> u32 {
        let distributor = config.distributor();
        // SAFETY: The caller guarantees valid register mappings and exclusive
        // access to the distributor.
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

            // Disable interrupt groups visible in the current security state. Clear RWP before
            // modifying shared interrupt configuration.
            writel_relaxed(dist + GICD_CTLR, control);
            wait_clear(dist + GICD_CTLR, GICD_CTLR_RWP, "GICD_CTLR.RWP");

            let enable_group1 = if const { C::CPU_CAP.has_erratum_rk3399_gic } {
                rk3399_group1_control(dist, control)
            } else {
                GICD_CTLR_ARE_NS | GICD_CTLR_ENABLE_G1A | GICD_CTLR_ENABLE_G1
            };

            // ITLinesNumber counts interrupts in 32-line chunks. The upper limit
            // for regular INTID is 1019.
            let typer = readl_relaxed(dist + GICD_TYPER);
            let irq_count = (((typer & GICD_TYPER_LINES_MASK) + 1) * 32).min(MAX_GIC_IRQS);
            let irqs = irq_count as usize;
            assert!(
                !const { needs_rss::<C>() } || typer & GICD_TYPER_RSS != 0,
                "GICv3: topology requires RSS but distributor does not support it"
            );
            gic_dist_config(dist, irqs);
            wait_clear(dist + GICD_CTLR, GICD_CTLR_RWP, "GICD_CTLR.RWP");

            // Enable Group 1 and affinity routing. Board-type SPI routing will
            // be set individually later.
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

    /// Validate and wake this core's redistributor, then configure local interrupts and the system
    /// register interface.
    ///
    /// # Safety
    ///
    /// Global initialization must be complete and visible to this core. The GICR window must have a
    /// valid Device mapping, EL1 must be able to access GIC system registers. On entry, this core's
    /// IRQ must be masked, and `cpuid` must belong to this core.
    /// If firmware manages `GICR_WAKER`, it must have already woken this core's redistributor.
    unsafe fn init_cpu<C: LoaderConfig>(&self, config: &Self::Config, cpuid: usize) {
        let physical = config.redistributors()[cpuid].start;
        let mpidr = this_affinity();
        // The GICR_TYPER.Affinity_Value places the Aff3 portion of the MPIDR into the most
        // significant byte of a contiguous encoding.
        let affinity = (((mpidr >> 32) & 0xff) << 24) | (mpidr & 0x00ff_ffff);
        // SAFETY: The caller guarantees that GICR is mapped. This core writes to the register only
        // after verifying ownership.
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

    /// Program the board's affinity and trigger settings in the distributor while
    /// keeping each SPI disabled.
    ///
    /// # Safety
    ///
    /// Global initialization must be complete and visible to the calling core. Keep exclusive
    /// access to the distributor during the call.
    /// The board-level UART must remain available.
    unsafe fn init_spi_routes<C: LoaderConfig>(&self) {
        let mut routes = spi_routes::<C>().peekable();
        if routes.peek().is_none() {
            return;
        }
        print!("SPI routes:");
        // SAFETY: Global initialization published the distributor base address and interrupt range.
        let &Distributor { base, irqs } = unsafe { self.dist.get_ref() };
        for (cpuid, route) in routes {
            let intid = route.intid as usize;
            assert!(intid < irqs, "GICv3 does not implement SPI {intid}");
            let affinity = C::CPU_MAP[cpuid].mpidr_affinity();

            // SAFETY: The distributor mapping is valid. The caller has exclusive register access
            // and the INTID is valid.
            unsafe {
                // IRM remains zero and is precisely delivered to a specified
                // core as per Aff3 to Aff0.
                writeq_relaxed(base + GICD_IROUTER + intid * 8, affinity);

                // ICFGR triggers high-level control for each SPI. Writing zero causes a level
                // trigger, writing one causes an edge trigger.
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
///
/// This core must exclusively own the mapped distributor, with all interrupt groups disabled. The
/// CPU interface must be accessible to this core.
#[inline(always)]
unsafe fn rk3399_group1_control(dist: usize, control: u32) -> u32 {
    let mut control = control;
    // SAFETY: The caller guarantees that the interrupt group is disabled, this core has masked
    // IRQs, and access to the registers is permitted.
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
        // In dual-security state, the RK3399 exposes MMIO to the secure view.
        // Bit 4 is ARE_S and bit 5 is ARE_NS. Bit 1 enables Non-secure Group 1.
        (control & GICD_CTLR_ARE_NS) | GICD_CTLR_ARE_NS_SECURE_VIEW | GICD_CTLR_ENABLE_G1A
    }
}

const fn needs_rss<C: LoaderConfig>() -> bool {
    // The SGI target list has a 16-bit field. When the high half-byte of Aff0 is non-zero, RSS must
    // be used to select the target range.
    let mut cpus = C::CPU_MAP;
    while let Some((cpu, remaining)) = cpus.split_first() {
        if cpu.mpidr_affinity() & MPIDR_AFF0_RS_MASK != 0 {
            return true;
        }
        cpus = remaining;
    }
    false
}

/// Wait for the device to complete register state transition.
///
/// # Safety
///
/// `addr` must point to a readable 32-bit device register, and the mapping must
/// remain valid during the call.
unsafe fn wait_clear(addr: usize, mask: u32, name: &str) {
    for _ in 0..REGISTER_WAIT_SPINS {
        // SAFETY: The caller guarantees register readability.
        if unsafe { readl_relaxed(addr) } & mask == 0 {
            return;
        }
        cpu_relax();
    }
    panic!("GICv3: timed out waiting for {name} to clear");
}

/// Configure group, default trigger mode, and priority for a regular SPI,
/// and clear any pending state.
///
/// # Safety
///
/// `dist` must be a valid GICD device virtual base address, `irqs` must be the exclusive upper
/// bound of regular INTID.
/// The distributor must be disabled and the caller must have exclusive access throughout the call.
unsafe fn gic_dist_config(dist: usize, irqs: usize) {
    // SAFETY: The caller guarantees valid mappings, the correct INTID range and exclusive
    // access to the distributor.
    unsafe {
        // IGROUPR: Writing a bit enables Group 1. Disable SPI and clear
        // its active and pending bits.
        for intid in (FIRST_SPI..irqs).step_by(32) {
            writel_relaxed(dist + GICD_IGROUPR + intid / 8, u32::MAX);
            writel_relaxed(dist + GICD_ICENABLER + intid / 8, u32::MAX);
            writel_relaxed(dist + GICD_ICACTIVER + intid / 8, u32::MAX);
            writel_relaxed(dist + GICD_ICPENDR + intid / 8, u32::MAX);
        }

        // ICFGR each register covers 16 interrupts. Level-triggered when
        // the trigger bit is cleared.
        for intid in (FIRST_SPI..irqs).step_by(16) {
            writel_relaxed(dist + GICD_ICFGR + intid / 4, 0);
        }

        // IPRIORITYR each register covers four interrupts, written with default priority 0xa0.
        for intid in (FIRST_SPI..irqs).step_by(4) {
            writel_relaxed(dist + GICD_IPRIORITYR + intid, GIC_INT_DEF_PRI_X4);
        }
    }
}

/// Wake this core's redistributor.
///
/// # Safety
///
/// `rdist` must be the valid Device virtual base of this core's redistributor. Keep exclusive
/// access to the redistributor throughout the call.
unsafe fn wake_rdist(rdist: usize) {
    // SAFETY: The caller guarantees that this core's GICR address is valid and that the core has
    // exclusive access to its registers.
    unsafe {
        // Clear ProcessorSleep to initiate wakeup. Only after ChildrenAsleep is cleared can the
        // interface receive interrupts.
        let addr = rdist + GICR_WAKER;
        let waker = readl_relaxed(addr) & !GICR_WAKER_PROCESSOR_SLEEP;
        writel_relaxed(addr, waker);
        wait_clear(addr, GICR_WAKER_CHILDREN_ASLEEP, "GICR_WAKER.ChildrenAsleep");
    }
}

/// Configure local interrupts in this core's redistributor SGI frame.
///
/// # Safety
///
/// The RD and SGI frames of this core's redistributor must be mapped and awake. Keep exclusive
/// access to the registers and mask IRQs during the call.
unsafe fn rdist_init(rdist: usize) {
    // SAFETY: The caller guarantees that this core GICR frame is valid, awakened, and exclusively
    // owned by this core.
    unsafe {
        let sgi = rdist + GICR_SGI_BASE;
        // This core SGI and PPI are assigned to Group 1. Clear active and
        // pending flags, and disable PPI.
        writel_relaxed(sgi + GICR_IGROUPR0, u32::MAX);
        writel_relaxed(sgi + GICR_ICACTIVER0, u32::MAX);
        writel_relaxed(sgi + GICR_ICENABLER0, GIC_INT_EN_CLR_PPI);
        writel_relaxed(sgi + GICR_ICPENDR0, u32::MAX);

        // Enable SGI 0–15, configure the configured PPI as level-triggered, then set
        // priority to 0xa0 uniformly.
        writel_relaxed(sgi + GICR_ISENABLER0, GIC_INT_EN_SET_SGI);
        writel_relaxed(sgi + GICR_ICFGR1, 0);
        for intid in (0..FIRST_SPI).step_by(4) {
            writel_relaxed(sgi + GICR_IPRIORITYR + intid, GIC_INT_DEF_PRI_X4);
        }
        wait_clear(rdist + GICR_CTLR, GICR_CTLR_RWP, "GICR_CTLR.RWP");
    }
}

/// Expose this core's `GICv3` system register interface.
///
/// # Safety
///
/// This core must operate at EL1, EL2, or firmware must enable GIC system registers. Upon
/// invocation, this core's IRQ must be masked.
#[inline(always)]
unsafe fn enable_system_registers() {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::arch::asm;

            use moa_barrier::context_sync;

            const ICC_SRE_EL1_SRE: u64 = 1;

            // SAFETY: The caller guarantees EL1 GIC system register access privileges and IRQs on
            // this core masking.
            unsafe {
                // When SRE is enabled, use it directly. When enabled, retain the
                // original values of DIB and DFB.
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

/// Probe whether Group 0 is controlled by the current exception level in the Linux manner.
///
/// # Safety
///
/// This core must support enabling the GIC system register interface. Mask
/// IRQ and FIQ during probing.
#[inline(always)]
unsafe fn group0_accessible() -> bool {
    // SAFETY: The caller guarantees that this core can enable the system register interface.
    unsafe { enable_system_registers() };
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            let control: u64;
            let readback: u64;
            // SAFETY: During probing, this core masks interrupts. Immediately restores PMR after
            // probing completes.
            unsafe {
                core::arch::asm!("mrs {}, icc_ctlr_el1", out(reg) control, options(nomem, nostack, preserves_flags));
                // PRIbits are encoded as bits minus one. Select the lowest writable bit.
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
            // When EL3 manages Group 0, the Non-secure PMR view discards this bit.
            readback != 0
        },
        _ => unreachable!("GICv3 CPU interface requires an AArch64 bare-metal softfloat target"),
    }
}

/// Enable and configure this core's Group 1 CPU interface.
/// # Safety
///
/// This core must be in EL1, EL2, or firmware must have enabled GIC system register access. Upon
/// invocation, this core's IRQ must be masked.
unsafe fn cpu_interface_init(needs_rss: bool) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::arch::asm;

            use moa_barrier::context_sync;

            const ICC_PMR_DEFAULT: u64 = 0xf0;
            const ICC_CTLR_EOIMODE: u64 = 1 << 1;
            const ICC_CTLR_RSS: u64 = 1 << 18;
            const ICC_IGRPEN1_ENABLE: u64 = 1;

            // SAFETY: The caller guarantees EL1 GIC system register access privileges and IRQs on
            // this core masking.
            unsafe {
                enable_system_registers();

                // PMR grants priority values less than 0xf0, with BPR1 set to the hardware-defined
                // minimum boundary.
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

                // Separate priority lowering and deactivation.
                asm!(
                    "msr icc_ctlr_el1, {ctlr}",
                    ctlr = in(reg) ctlr | ICC_CTLR_EOIMODE,
                    options(nomem, nostack, preserves_flags),
                );
                context_sync();

                // After interface configuration is completed, enable Group 1
                // interrupt reception for this core.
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
