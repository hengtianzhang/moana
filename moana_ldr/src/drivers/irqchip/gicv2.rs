//! Boot initialization of the `GICv2` distributor and CPU interface.
//!
//! The primary core configures shared SPIs. Each core configures its own SGIs, PPIs and CPU
//! interface.
//! Global initialization clears configurable SPI targets. After the target core registers the
//! hardware target bits, board-type routing is written.
//! The platform provides interrupt grouping via `GICD_IGROUPR`, preemption priority boundary via
//! `GICC_BPR`, and PPI trigger type via `GICD_ICFGR1`.

use core::sync::atomic::{AtomicU64, Ordering};

use moa_boot::{FIRST_PPI, FIRST_SPI, GicV2Config, MAX_GIC_IRQS, MmioRanges};
use moa_mmio::{readl_relaxed, writel, writel_relaxed};
use moa_sync::InitOnce;
use moa_uapi::PhysRange;

use super::dispatch::Irqchip;
use crate::config::{IrqTrigger, LoaderConfig, spi_routes};
use crate::cpus::this_affinity;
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
const GICD_INT_DEF_PRI_X4: u32 = u32::from_le_bytes([GicV2Config::DEFAULT_PRIORITY; 4]);
const GICD_SGI_MASKED_PRI_X4: u32 = u32::from_le_bytes([GicV2Config::MASKED_SGI_PRIORITY; 4]);
const GICD_INT_EN_SET_SGI: u32 = 0x0000_ffff;
const GICD_INT_EN_CLR_PPI: u32 = 0xffff_0000;

const GIC_CPU_CTRL: usize = 0x000;
const GIC_CPU_PRIMASK: usize = 0x004;
const GIC_CPU_ACTIVEPRIO: usize = 0x0d0;
const GIC_CPU_IDENT: usize = 0x0fc;

const GICC_ENABLE: u32 = 1;
const GICC_INT_PRI_THRESHOLD: u32 = 0xf0;
const GICC_DIS_BYPASS_MASK: u32 = 0x1e0;
const GICC_EOIMODE: u32 = 1 << 9;
const GICC_IIDR_ARCH_SHIFT: u32 = 16;
const GICC_IIDR_ARCH_MASK: u32 = 0xf << GICC_IIDR_ARCH_SHIFT;
const GICC_IIDR_MASK: u32 = 0x00ff_0fff;
const GICC_IIDR_GICV2: u32 = 0x0002_043b;

#[derive(Clone, Copy, Debug)]
struct Registers {
    dist: usize,
    cpu: usize,
    irqs: usize,
}

/// Loader's `GICv2` runtime state.
pub(super) struct GicV2 {
    regs: InitOnce<Registers>,
    // The offset in the GICD_ITARGETSR hardware target field, with the value being the MPIDR
    // affinity of the core.
    affinities: [AtomicU64; GicV2Config::MAX_CPUS],
    // Once all cores have registered, organize SGI target masks by logical core ID for the kernel
    // to use when sending SGIs.
    targets: InitOnce<[u8; GicV2Config::MAX_CPUS]>,
}

impl GicV2 {
    fn target_mask(&self, affinity: u64) -> u8 {
        let bit =
            self.affinities.iter().position(|cpu| cpu.load(Ordering::Relaxed) == affinity).unwrap();
        1 << bit
    }
}

const impl MmioRanges<GicV2Config> for GicV2 {
    fn mmio_ranges(config: &GicV2Config) -> &[PhysRange] {
        GicV2Config::mmio_ranges(config)
    }
}

impl Irqchip for GicV2 {
    type Config = GicV2Config;

    /// Configure the distributor, clear configurable SPI targets and leave SPIs disabled.
    ///
    /// # Safety
    ///
    /// Two MMIO base addresses must respectively point to GICD and GICC instances that have valid
    /// Device mappings.
    /// The interrupts to be configured must be visible to the loader in its current secure state.
    /// Must be called once from the boot core, during which the controller must be exclusively
    /// occupied and local IRQs must be masked.
    /// The board-level UART must be initialized.
    unsafe fn init_global<C: LoaderConfig>(&self, config: &Self::Config) -> u32 {
        let distributor = config.distributor();
        let cpu_interface = config.cpu_interface();
        // SAFETY: The caller guarantees valid register mapping and exclusive
        // access to the controller.
        let (version, irq_count) = unsafe {
            let dist = phys_to_device_virt(distributor);
            let cpu = phys_to_device_virt(cpu_interface);

            // Write zero to GICD_CTLR to stop forwarding before configuring shared interrupts.
            writel_relaxed(dist + GIC_DIST_CTRL, 0);

            // ITLinesNumber encodes the number of 32-interrupt register banks minus one. The
            // highest valid INTID is 1019.
            let typer = readl_relaxed(dist + GIC_DIST_CTR);
            let irq_count = (((typer & GICD_TYPER_LINES_MASK) + 1) * 32).min(MAX_GIC_IRQS);
            let irqs = irq_count as usize;

            // ITARGETSR each 32-bit register covers four SPI. Writing zero clears all configurable
            // targets.
            // After target core registration, the init_spi_routes function writes routes
            // individually based on board type configuration.
            for intid in (FIRST_SPI..irqs).step_by(4) {
                writel_relaxed(dist + GIC_DIST_TARGET + intid, 0);
            }

            gic_dist_config(dist, irqs);

            // The write-l barrier of writel ensures that the SPI configuration precedes the enable
            // write to GICD_CTLR.
            writel(dist + GIC_DIST_CTRL, GICD_ENABLE);
            self.regs.set(Registers { dist, cpu, irqs });
            let iidr = readl_relaxed(cpu + GIC_CPU_IDENT);
            let version = (iidr & GICC_IIDR_ARCH_MASK) >> GICC_IIDR_ARCH_SHIFT;
            (version, irq_count)
        };
        println!(
            "GICv{version}: GICD={:#018x}, GICC={:#018x}, SPIs={}",
            distributor.value(),
            cpu_interface.value(),
            irq_count as usize - FIRST_SPI
        );
        irq_count
    }

    /// Configure this core's interface and priority, and record the hardware target bits.
    ///
    /// # Safety
    ///
    /// Global initialization must be complete and visible to this core. The call must be made when
    /// this core's IRQ is masked. `cpuid` must be the logical ID of the current core.
    unsafe fn init_cpu<C: LoaderConfig>(&self, _: &Self::Config, _: usize) {
        let mpidr_affinity = this_affinity();
        // SAFETY: Global initialization published the base address. This core accesses banked
        // distributor and CPU interface registers.
        unsafe {
            let &Registers { dist, cpu, .. } = self.regs.get_ref();

            // ITARGETSR0–7 are read by each core to obtain the target bits for this core.
            // Bit-by-bit registration of MPIDR affinity translates the board-level affinity into
            // hardware masks required for SPI route routing.
            let target = cpu_target_mask(dist);
            self.affinities[target.trailing_zeros() as usize]
                .store(mpidr_affinity, Ordering::Relaxed);

            gic_cpu_config(dist);

            // Identify v2 CPU interface via GICC_IIDR, then clear APR0–3 to reset active priority.
            if readl_relaxed(cpu + GIC_CPU_IDENT) & GICC_IIDR_MASK == GICC_IIDR_GICV2 {
                for offset in (0..16).step_by(4) {
                    writel_relaxed(cpu + GIC_CPU_ACTIVEPRIO + offset, 0);
                }
            }

            writel_relaxed(cpu + GIC_CPU_PRIMASK, GICC_INT_PRI_THRESHOLD);
            // Keep the bypass disable bit, separate priority reduction and deactivation.
            let bypass = readl_relaxed(cpu + GIC_CPU_CTRL) & GICC_DIS_BYPASS_MASK;
            writel(cpu + GIC_CPU_CTRL, bypass | GICC_ENABLE | GICC_EOIMODE);
        }
    }

    /// Set the SPI's destination and trigger mode, keeping interrupts disabled.
    ///
    /// # Panics
    ///
    /// Triggered when SPI number is out of hardware range, or target
    /// affinity has not been registered.
    ///
    /// # Safety
    ///
    /// Global initialization must be complete, and the initialization result of this core must be
    /// visible to the calling core. Exclusive access to Distributor must be held during the call,
    /// and the board-level UART must remain available.
    unsafe fn init_spi_routes<C: LoaderConfig>(&self) {
        let mut targets = [0; GicV2Config::MAX_CPUS];
        for (target, cpu) in targets.iter_mut().zip(C::CPU_MAP) {
            *target = self.target_mask(cpu.mpidr_affinity());
        }
        // SAFETY: The primary core has observed every core's registration and has
        // yet to hand off boot data.
        unsafe { self.targets.set(targets) };
        let mut routes = spi_routes::<C>().peekable();
        if routes.peek().is_none() {
            return;
        }
        print!("SPI routes:");
        // SAFETY: Global initialization has published the register base
        // address and interrupt range.
        let &Registers { dist, irqs, .. } = unsafe { self.regs.get_ref() };
        for (cpuid, route) in routes {
            let intid = route.intid as usize;
            assert!(intid < irqs, "GICv2 does not implement SPI {intid}");
            let affinity = C::CPU_MAP[cpuid].mpidr_affinity();
            let target_mask = targets[cpuid];

            // SAFETY: The distributor mapping is valid. The caller has exclusive register access
            // and the INTID is valid.
            unsafe {
                // Update the byte occupied by the target SPI, preserving the other three routes in
                // the same register.
                let target_reg = dist + GIC_DIST_TARGET + (intid & !3);
                let target_shift = (intid % 4) * 8;
                let targets = readl_relaxed(target_reg) & !(0xff << target_shift);
                writel_relaxed(target_reg, targets | (u32::from(target_mask) << target_shift));

                // Each ICFGR manages 16 interrupts. For this SPI, writing zero to the trigger bit
                // configures it as level-triggered, and writing one
                // configures it as edge-triggered.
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
        // SAFETY: The primary core populates the mask table before handoff. It remains read-only
        // while writing all trailing tables.
        let targets = unsafe { self.targets.get_ref() };
        &targets[..C::CPU_MAP.len()]
    }
}

pub(super) static GIC: GicV2 = GicV2 {
    regs: InitOnce::uninit(),
    affinities: [const { AtomicU64::new(UNREGISTERED_AFFINITY) }; GicV2Config::MAX_CPUS],
    targets: InitOnce::new([0; GicV2Config::MAX_CPUS]),
};

/// Read the hardware target bits for the current core from the banked ITARGETSR.
///
/// # Safety
///
/// `dist` must be the current controller's valid Device virtual base address.
unsafe fn cpu_target_mask(dist: usize) -> u8 {
    // SAFETY: The caller guarantees that GICD is mapped, and all accessed
    // registers are 32-bit aligned.
    unsafe {
        for offset in (0..FIRST_SPI).step_by(4) {
            let [a, b, c, d] = readl_relaxed(dist + GIC_DIST_TARGET + offset).to_le_bytes();
            let mask = a | b | c | d;
            if mask != 0 {
                assert!(mask.is_power_of_two(), "invalid GICv2 local CPU target mask {mask:#x}");
                return mask;
            }
        }

        // When there is a single CPU interface, ITARGETSR can be read as zero, and the SPI target
        // is fixed to that interface.
        assert_eq!(
            readl_relaxed(dist + GIC_DIST_CTR) & GICD_TYPER_CPU_NUMBER_MASK,
            0,
            "GICv2 local CPU target mask is missing"
        );
        1
    }
}

/// Configure the SPI's default trigger mode and priority, and clear any pending interrupt states
/// prior to startup.
///
/// # Safety
///
/// `dist` must be a valid GICD device virtual base address, `irqs` must be the valid INTID upper
/// bound for that controller.
/// The distributor must be disabled and exclusively accessible throughout the call.
unsafe fn gic_dist_config(dist: usize, irqs: usize) {
    // SAFETY: The caller guarantees a valid distributor mapping, a valid INTID
    // range and exclusive access.
    unsafe {
        // ICFGR: each interrupt occupies two bits. Clearing the high bit selects level-triggered,
        // valid when input is high.
        for intid in (FIRST_SPI..irqs).step_by(16) {
            writel_relaxed(dist + GIC_DIST_CONFIG + intid / 4, 0);
        }

        // IPRIORITYR each 32-bit register covers four SPIs, written with default priority 0xa0.
        for intid in (FIRST_SPI..irqs).step_by(4) {
            writel_relaxed(dist + GIC_DIST_PRI + intid, GICD_INT_DEF_PRI_X4);
        }

        // Write to ICACTIVER, ICENABLER, and ICPENDR to clear, each group clearing 32 SPI.
        // Clear active, disable, clear pending in sequence. Level-sensitive inputs may be
        // re-suspended if they remain active.
        for intid in (FIRST_SPI..irqs).step_by(32) {
            writel_relaxed(dist + GIC_DIST_ACTIVE_CLEAR + intid / 8, u32::MAX);
            writel_relaxed(dist + GIC_DIST_ENABLE_CLEAR + intid / 8, u32::MAX);
            writel_relaxed(dist + GIC_DIST_PENDING_CLEAR + intid / 8, u32::MAX);
        }
    }
}

/// Configure local SGIs and PPIs through banked distributor registers.
///
/// # Safety
///
/// `dist` must be a valid GICD device virtual base address. During invocation, this core must mask
/// IRQs and exclusively configure SGI and PPI for this core.
unsafe fn gic_cpu_config(dist: usize) {
    // SAFETY: The caller guarantees a valid distributor mapping and exclusive access
    // to this core's registers.
    unsafe {
        // The banked group 0 register low 16 bits correspond to SGI, and high 16 bits correspond to
        // PPI.
        // Clear active bits for two types of interrupts, disable PPI, and clear its pending status.
        writel_relaxed(dist + GIC_DIST_ACTIVE_CLEAR, u32::MAX);
        writel_relaxed(dist + GIC_DIST_ENABLE_CLEAR, GICD_INT_EN_CLR_PPI);
        writel_relaxed(dist + GIC_DIST_PENDING_CLEAR, GICD_INT_EN_CLR_PPI);

        // CPENDSGIR has a source byte per SGI. Writing 0xff clears pending status for all source
        // cores, then ISENABLER is used to enable SGIs 0 to 15.
        for offset in (0..FIRST_PPI).step_by(4) {
            writel_relaxed(dist + GIC_DIST_SGI_PENDING_CLEAR + offset, u32::MAX);
        }
        writel_relaxed(dist + GIC_DIST_ENABLE_SET, GICD_INT_EN_SET_SGI);

        // Partially implemented SGI is always enabled and restored upon the first user Ack via
        // priority masking.
        for intid in (0..FIRST_PPI).step_by(4) {
            writel_relaxed(dist + GIC_DIST_PRI + intid, GICD_SGI_MASKED_PRI_X4);
        }
        for intid in (FIRST_PPI..FIRST_SPI).step_by(4) {
            writel_relaxed(dist + GIC_DIST_PRI + intid, GICD_INT_DEF_PRI_X4);
        }
    }
}
