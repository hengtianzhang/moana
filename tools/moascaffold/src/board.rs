//! Generate a loader and kernel configuration based on the target build plan.

use std::fmt::Write as _;
use std::io::{self, Error};

use moa_boot::{GicV3Config, IrqchipConfig};
use moaqemu::Qemu;
use moatargets::{ConstItem, CorePlan, LoaderPlan, Scope, SharedUserPlan, TargetId, TargetSpec};

use crate::example::{PcieMsi, PcieMsiRoute};
use crate::moa::align::align_down;
use crate::moa::sizes::Sizes;

const QEMU_UART: u64 = 0x0900_0000;
const RTC: u64 = 0x0901_0000;
const FW_CFG: u64 = 0x0902_0000;
const QEMU_ITS: u64 = 0x0808_0000;
const QEMU_ECAM: u64 = 0x40_1000_0000;
const QEMU_PCI_MMIO: u64 = 0x1000_0000;
const PCIE_MSI_CFG: &str = "feature = \"example-pcie_msi\"";

const RK3399_RAM_START: u64 = u64::SZ_16M;
const RK3399_RAM_END: u64 = u64::SZ_512M;
const RK3399_LOAD_ADDRESS: u64 = u64::SZ_32M;
const RK3399_UART2: u64 = 0xff1a_0000;

pub(crate) const PROJECT_APP_RAM: u64 = u64::SZ_2M;

enum Layout {
    Qemu { ram_end: u64 },
    Rk3399,
}

impl Layout {
    const fn ram(&self) -> (u64, u64) {
        match *self {
            Self::Qemu { ram_end } => (Qemu::RAM_BASE, ram_end),
            Self::Rk3399 => (RK3399_RAM_START, RK3399_RAM_END),
        }
    }
}

pub(crate) struct Board {
    pub(crate) spec: TargetSpec,
    pub(crate) cores: Vec<CorePlan>,
    pub(crate) loader: LoaderPlan,
    pub(crate) user: SharedUserPlan,
    layout: Layout,
}

impl Board {
    pub(crate) fn new(target: TargetId) -> io::Result<Self> {
        let board = if target == TargetId::Rk3399 {
            Self::from_spec(&target.spec(), Layout::Rk3399)
        } else {
            let qemu = Qemu::for_target(target).ok_or_else(|| {
                Error::other(format!("no board configuration for {}", target.name()))
            })?;
            Self::from_qemu(&qemu)
        };
        board.map_err(|error| Error::other(format!("target {}: {error}", target.name())))
    }

    fn from_qemu(qemu: &Qemu) -> io::Result<Self> {
        qemu.validate_run(qemu.cpus.default, qemu.memory_mib.default).map_err(Error::other)?;
        let mut spec = qemu.target;
        let cpus = &spec.cpus[..qemu.cpus.default];
        spec.cpus = cpus;
        // The CPU index, CPU_MAP index, and GICR table entry are ordered identically.
        if let IrqchipConfig::GicV3(config) = &spec.irqchip {
            let ranges = config.redistributors().get(..cpus.len()).ok_or_else(|| {
                Error::other("GICv3 redistributor table must cover every QEMU CPU")
            })?;
            spec.irqchip = IrqchipConfig::GicV3(GicV3Config::new(config.distributor(), ranges));
        }
        let ram_end = Qemu::RAM_BASE + qemu.memory_mib.default as u64 * u64::SZ_1M;
        Self::from_spec(&spec, Layout::Qemu { ram_end })
    }

    fn from_spec(spec: &TargetSpec, layout: Layout) -> io::Result<Self> {
        let plan = spec.build_plan().map_err(Error::other)?;
        let user = plan.shared_user_plan().map_err(Error::other)?;
        let cores = plan.core_groups().collect();
        let affinities: Vec<_> = spec.cpus.iter().map(|cpu| cpu.mpidr_affinity).collect();
        let loader = spec.loader_plan(&affinities).map_err(Error::other)?;
        Ok(Self { spec: *spec, cores, loader, user, layout })
    }

    pub(crate) const fn load_address(&self) -> u64 {
        match self.layout {
            Layout::Qemu { .. } => Qemu::KERNEL_LOAD_ADDRESS,
            Layout::Rk3399 => RK3399_LOAD_ADDRESS,
        }
    }

    pub(crate) fn kernel_source(&self, core: &CorePlan, examples: bool) -> String {
        let mut source = boot_imports("moana", self.spec.irqchip.version());
        source.push_str("use moana::config::KernelConfig;\n");
        if examples {
            source.push_str("use moana::config::{SuspendConfig, SuspendState, Tick};\n");
        }
        source.push_str("\n#[moana::runtime]\nstruct Board;\n");
        write_boot_config(&mut source, &core.constants(Scope::Kernel));
        source.push_str("\nimpl KernelConfig for Board {\n");
        for item in core.kernel_config_constants() {
            writeln!(source, "    const {}: {} = {};", item.name, item.value.ty(), item.value)
                .unwrap();
        }
        if examples {
            source.push_str(
                r"
    const SUSPEND: SuspendConfig = {
        let standby = SuspendState {
            parameter: 0,
            exit_ticks: Tick::ZERO,
            timer_wakes: false,
            quiesce_gic: false,
            save_distributor: false,
        };
        SuspendConfig {
            light: Some(standby),
            deep: Some(SuspendState { parameter: 1 << 16, ..standby }),
        }
    };
",
            );
        }
        source.push_str("}\n");
        source
    }

    pub(crate) fn pcie_msi(&self) -> Option<PcieMsi> {
        if !matches!(self.layout, Layout::Qemu { .. }) || self.spec.irqchip.version() != 3 {
            return None;
        }
        let receiver = u16::try_from(self.spec.cpus.len() - 1).unwrap();
        Some(PcieMsi {
            ecam: QEMU_ECAM,
            mmio: QEMU_PCI_MMIO,
            mmio_bytes: u64::SZ_4M,
            its: QEMU_ITS,
            message_address: QEMU_ITS + 0x1_0040,
            owner: 0,
            routes: vec![
                PcieMsiRoute { device: 2, event: 0, cpu: receiver },
                PcieMsiRoute { device: 5, event: 7, cpu: 0 },
                PcieMsiRoute { device: 7, event: 13, cpu: receiver },
            ],
        })
    }

    pub(crate) fn loader_source(&self, examples: bool) -> String {
        let mut source = boot_imports("moana_ldr", self.spec.irqchip.version());
        let pcie = examples.then(|| self.pcie_msi()).flatten();
        if pcie.is_some() {
            writeln!(source, "#[cfg({PCIE_MSI_CFG})]\nuse moana_ldr::config::{{ItsConfig, ItsDevice, ItsInstance}};").unwrap();
        }
        source.push_str("use moana_ldr::config::{BootResourceRam, CpuMapEntry, IrqTrigger, LoaderConfig, SerialBaudrate, SerialConfig, SpiConfig};\n");
        match self.layout {
            Layout::Qemu { .. } => source.push_str("use moana_ldr::config::Pl011Config;\n"),
            Layout::Rk3399 => source.push_str("use moana_ldr::config::{SerialDataBits, SerialLineConfig, SerialParity, SerialStopBits, Uart16550Config, Uart16550IoWidth, Uart16550Registers};\n"),
        }
        source.push_str("\n#[moana_ldr::runtime_ldr]\nstruct Board;\n");
        write_boot_config(&mut source, self.loader.constants());
        let (ram_base, ram_end) = self.layout.ram();
        let cpu_count = self.spec.cpus.len() as u64;
        let shared = if examples {
            // The huge page region starts from an integer GiB boundary, with private RAM and other
            // shared regions reserved beforehand.
            let (large_start, large_end, console_end) = if ram_end >= ram_base + u64::SZ_2G {
                let end = align_down(ram_end, u64::SZ_1G);
                let start = end - u64::SZ_1G;
                (start, end, start - u64::SZ_4K)
            } else {
                (ram_end, ram_end, ram_end)
            };
            let console_start = console_end - u64::SZ_4K - cpu_count * u64::SZ_16K;
            // Leave one page between sections, ensuring the kernel's delivered shared untyped
            // region remains isolated.
            let scratch_end = console_start - u64::SZ_4K;
            [
                (scratch_end - u64::SZ_64K, scratch_end),
                (console_start, console_end),
                (large_start, large_end),
            ]
        } else {
            [(ram_end, ram_end); 3]
        };
        let resources_end = shared[0].0;
        let resources_start = resources_end - PROJECT_APP_RAM;
        let stride = align_down((resources_start - ram_base) / cpu_count, u64::SZ_2M);
        let name = self.spec.name;
        let domains = if examples { 2 } else { 1 };
        writeln!(
            source,
            "\nimpl LoaderConfig for Board {{\n    const BOARDNAME: &'static str = {name:?};"
        )
        .unwrap();
        writeln!(
            source,
            "    const LOADER_ALLOC_RAM: PhysRange = PhysRange::new({:#x}, {:#x});",
            ram_base + u64::SZ_4K,
            ram_base + 9 * u64::SZ_4K
        )
        .unwrap();
        writeln!(source, "    const LOADER_RAM: &'static [PhysRange] = &[PhysRange::new({ram_base:#x}, {ram_end:#x})];").unwrap();
        writeln!(
            source,
            "    const BOOT_RESOURCES: BootResourceRam = BootResourceRam {{
        ram: PhysRange::new({resources_start:#x}, {resources_end:#x}),
        remaining_cpu: 0,
    }};"
        )
        .unwrap();
        match self.layout {
            Layout::Qemu { .. } => writeln!(source, "    const SERIAL: SerialConfig = SerialConfig::Pl011(Pl011Config::new(PhysAddr::from({QEMU_UART:#x}), 24_000_000, SerialBaudrate::B115200));").unwrap(),
            Layout::Rk3399 => writeln!(source, r"
    const SERIAL: SerialConfig = SerialConfig::Uart16550(Uart16550Config::new(
        PhysAddr::from({RK3399_UART2:#x}),
        &Uart16550Registers {{ offset: 0, shift: 2, width: Uart16550IoWidth::Word }},
        &SerialLineConfig {{
            clock_hz: 24_000_000,
            baudrate: SerialBaudrate::B1500000,
            data_bits: SerialDataBits::Eight,
            parity: SerialParity::None,
            stop_bits: SerialStopBits::One,
        }},
    ));").unwrap(),
        }
        if let Some(pcie) = pcie.as_ref() {
            write_its(&mut source, pcie);
        }
        source.push_str("    const SHARED_RAM: &'static [PhysRange] = &[\n");
        for (start, end) in shared {
            if start != end {
                writeln!(source, "        PhysRange::new({start:#x}, {end:#x}),").unwrap();
            }
        }
        source.push_str("    ];\n    const CPU_MAP: &'static [CpuMapEntry] = &[\n");
        for (i, cpu) in self.spec.cpus.iter().enumerate() {
            let start = ram_base + i as u64 * stride;
            let end = start + stride;
            let affinity = cpu.mpidr_affinity;
            let group = cpu.core_group;
            writeln!(source, "        CpuMapEntry::new({affinity:#x}, {group}, {domains}, &[PhysRange::new({start:#x}, {end:#x})],").unwrap();
            cpu_devices(&mut source, &self.layout, i, examples, pcie.as_ref());
            source.push_str("        ),\n");
        }
        source.push_str("    ];\n}\n");
        source.push_str(
            "\nmoana_ldr::embed_boot_packages!(env!(\"MOANA_KERNEL_PACKAGE\"), env!(\"MOANA_APP_PACKAGE\"));\n",
        );
        source
    }
}

fn write_its(source: &mut String, pcie: &PcieMsi) {
    writeln!(
        source,
        "    #[cfg({PCIE_MSI_CFG})]\n    const ITS: ItsConfig = ItsConfig {{\n        instances: &[ItsInstance {{ base: PhysAddr::from({:#x}) }}],\n        devices: &[",
        pcie.its,
    )
    .unwrap();
    for route in &pcie.routes {
        writeln!(
            source,
            "            ItsDevice {{ its: 0, device_id: {}, first_event: {}, targets: &[{}] }},",
            route.requester(),
            route.event,
            route.cpu,
        )
        .unwrap();
    }
    source.push_str("        ],\n    };\n");
}

fn boot_imports(runtime: &str, gic: u8) -> String {
    let range = if gic == 3 || runtime == "moana_ldr" { ", PhysRange" } else { "" };
    format!(
        "// Board boot parameters. The kernel and loader share the interrupt controller configuration.\n\nuse {runtime}::config::{{BootConfig, CpuCap, GicV{gic}Config, IrqchipConfig, PhysAddr{range}, PsciConduit}};\n"
    )
}

fn write_boot_config(source: &mut String, constants: &[ConstItem]) {
    source.push_str("\nimpl BootConfig for Board {\n");
    for item in constants {
        writeln!(source, "    const {}: {} = {};", item.name, item.value.ty(), item.value).unwrap();
    }
    source.push_str("}\n");
}

fn cpu_devices(
    source: &mut String,
    layout: &Layout,
    cpu: usize,
    examples: bool,
    pcie: Option<&PcieMsi>,
) {
    let pcie = pcie.filter(|pcie| pcie.owner == cpu);
    if cpu != 0 {
        source.push_str("            &[");
        if let Some(pcie) = pcie {
            write_pcie_ranges(source, pcie);
        }
        source.push_str("], &[],\n");
        return;
    }
    let (uart, intid) = match layout {
        Layout::Qemu { .. } => (QEMU_UART, 33),
        Layout::Rk3399 => (RK3399_UART2, 132),
    };
    write!(source, "            &[PhysRange::new({uart:#x}, {:#x})", uart + u64::SZ_4K).unwrap();
    if examples {
        for base in [RTC, FW_CFG] {
            write!(source, ", PhysRange::new({base:#x}, {:#x})", base + u64::SZ_4K).unwrap();
        }
    }
    if let Some(pcie) = pcie {
        source.push(',');
        write_pcie_ranges(source, pcie);
    }
    write!(source, "],\n            &[SpiConfig {{ intid: {intid}, trigger: IrqTrigger::Level }},")
        .unwrap();
    if examples {
        source.push_str(" SpiConfig { intid: 34, trigger: IrqTrigger::Level },");
    }
    source.push_str("],\n");
}

fn write_pcie_ranges(source: &mut String, pcie: &PcieMsi) {
    writeln!(
        source,
        "\n                #[cfg({PCIE_MSI_CFG})]\n                PhysRange::new({:#x}, {:#x}),\n                #[cfg({PCIE_MSI_CFG})]\n                PhysRange::new({:#x}, {:#x}),",
        pcie.ecam,
        pcie.ecam + u64::SZ_2M,
        pcie.mmio,
        pcie.mmio + pcie.mmio_bytes,
    )
    .unwrap();
}

#[cfg(test)]
mod tests {
    use moa_boot::{GicV3Config, IrqchipConfig};
    use moaqemu::Qemu;
    use moatargets::{Capability, ConstValue, CoreGroup, TargetId};

    use super::Board;

    #[test]
    fn generated_kernel_uses_the_target_local_interrupt_ids() {
        for id in [TargetId::QemuVirtCortexA53, TargetId::QemuVirtCortexA76NoCap] {
            let mut qemu = Qemu::for_target(id).unwrap();
            qemu.target.timer_intid = 28;
            qemu.target.pmu_intid = 24;
            let board = Board::from_qemu(&qemu).unwrap();
            let source = board.kernel_source(&board.cores[0], false);
            assert!(source.contains("const TIMER_INTID: u16 = 28;"));
            assert!(source.contains("const PMU_INTID: u16 = 24;"));
        }
    }

    #[test]
    fn generated_gicr_tables_match_qemu_cpu_topology() {
        const A72: TargetId = TargetId::QemuVirtCortexA72;
        const A76: TargetId = TargetId::QemuVirtCortexA76;
        const CASES: &[(TargetId, &[CoreGroup])] = &[
            (A72, &[CoreGroup { enable: &[Capability::Crc32], ..A72.spec().core_groups[0] }]),
            (A76, &[CoreGroup {
                enable: &[Capability::Crc32, Capability::Atomics],
                ..A76.spec().core_groups[0]
            }]),
        ];
        for &(id, groups) in CASES {
            let mut qemu = Qemu::for_target(id).unwrap();
            qemu.target.enable = &[Capability::Gicv3];
            qemu.target.core_groups = groups;
            let board = Board::from_qemu(&qemu).unwrap();
            let IrqchipConfig::GicV3(config) = &qemu.target.irqchip else {
                panic!("expected GICv3 for {}", id.name());
            };
            let ranges = &config.redistributors()[..board.spec.cpus.len()];
            assert!(ranges.len() < config.redistributors().len());
            let irqchip = IrqchipConfig::GicV3(GicV3Config::new(config.distributor(), ranges));
            let line =
                format!("    const IRQCHIP: IrqchipConfig = {};", ConstValue::Irqchip(irqchip));
            assert!(board.kernel_source(&board.cores[0], true).lines().any(|decl| decl == line));
            assert!(board.loader_source(true).lines().any(|decl| decl == line));
        }
    }
}
