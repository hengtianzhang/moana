//! 根据目标构建计划生成 QEMU 加载器和内核配置。

use std::fmt::Write as _;
use std::io::{self, Error};

use moa_boot::{GicV3Config, IrqchipConfig};
use moaqemu::Qemu;
use moatargets::{ConstItem, CorePlan, Cpu, LoaderPlan, LoaderRequirements, Scope, TargetId};

use crate::moa::align::align_down;
use crate::moa::sizes::Sizes;

const RAM_BASE: u64 = Qemu::RAM_BASE;
const UART: u64 = 0x0900_0000;
const RTC: u64 = 0x0901_0000;
const FW_CFG: u64 = 0x0902_0000;

pub(crate) const PROJECT_APP_RAM: u64 = u64::SZ_2M;

pub(crate) struct Board {
    pub(crate) qemu: Qemu,
    pub(crate) core: CorePlan,
    pub(crate) loader: LoaderPlan,
    pub(crate) cpus: &'static [Cpu],
}

impl Board {
    pub(crate) fn new(target: TargetId) -> io::Result<Self> {
        let qemu = Qemu::for_target(target).ok_or_else(|| {
            Error::other(format!("no QEMU board configuration for {}", target.name()))
        })?;
        Self::from_qemu(&qemu)
            .map_err(|error| Error::other(format!("target {}: {error}", target.name())))
    }

    fn from_qemu(qemu: &Qemu) -> io::Result<Self> {
        qemu.validate_run(qemu.cpus.default, qemu.memory_mib.default).map_err(Error::other)?;
        let mut spec = qemu.target;
        let cpus = &spec.cpus[..qemu.cpus.default];
        spec.cpus = cpus;
        // QEMU 的 CPU 索引、CPU_MAP 下标和 GICR 表项按相同顺序排列。
        if let IrqchipConfig::GicV3(config) = &spec.irqchip {
            let ranges = config.redistributors().get(..cpus.len()).ok_or_else(|| {
                Error::other("GICv3 redistributor table must cover every QEMU CPU")
            })?;
            spec.irqchip = IrqchipConfig::GicV3(GicV3Config::new(config.distributor(), ranges));
        }
        let plan = spec.build_plan().map_err(Error::other)?;
        let core =
            plan.core_groups().next().ok_or_else(|| Error::other("target has no core group"))?;
        let affinities: Vec<_> = cpus.iter().map(|cpu| cpu.mpidr_affinity).collect();
        let loader =
            spec.loader_plan(&affinities, LoaderRequirements::default()).map_err(Error::other)?;
        Ok(Self { qemu: *qemu, core, loader, cpus })
    }

    pub(crate) fn kernel_source(&self, examples: bool) -> String {
        let mut source = boot_imports("moana", self.qemu.target.irqchip.version());
        source.push_str("use moana::config::KernelConfig;\n");
        if examples {
            source.push_str("use moana::config::{SuspendConfig, SuspendState, Tick};\n");
        }
        source.push_str("\n#[moana::runtime]\nstruct Board;\n");
        write_boot_config(&mut source, &self.core.constants(Scope::Kernel));
        source.push_str("\nimpl KernelConfig for Board {\n");
        for item in self.core.kernel_config_constants() {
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

    pub(crate) fn loader_source(&self, examples: bool) -> String {
        let mut source = boot_imports("moana_ldr", self.qemu.target.irqchip.version());
        source.push_str("use moana_ldr::config::{CpuMapEntry, IrqTrigger, LoaderConfig, Pl011Config, SerialBaudrate, SerialConfig, SpiConfig};\n");
        source.push_str("\n#[moana_ldr::runtime_ldr]\nstruct Board;\n");
        write_boot_config(&mut source, self.loader.constants());
        let ram_end = RAM_BASE + self.qemu.memory_mib.default as u64 * u64::SZ_1M;
        let cpu_count = self.cpus.len() as u64;
        let shared = if examples {
            // 大页区从整 GiB 边界开始，前面保留私有 RAM 和其他共享区。
            let (large_start, large_end, console_end) = if ram_end >= RAM_BASE + u64::SZ_2G {
                let end = align_down(ram_end, u64::SZ_1G);
                let start = end - u64::SZ_1G;
                (start, end, start - u64::SZ_4K)
            } else {
                (ram_end, ram_end, ram_end)
            };
            let console_start = console_end - u64::SZ_4K - cpu_count * u64::SZ_16K;
            // 每段之间留一页，保持内核交付的共享 Untyped 区间独立。
            let scratch_end = console_start - u64::SZ_4K;
            [
                (scratch_end - u64::SZ_64K, scratch_end),
                (console_start, console_end),
                (large_start, large_end),
            ]
        } else {
            [(ram_end - PROJECT_APP_RAM, ram_end), (ram_end, ram_end), (ram_end, ram_end)]
        };
        let stride = align_down((shared[0].0 - RAM_BASE) / cpu_count, u64::SZ_2M);
        let name = self.qemu.target.name;
        let domains = if examples { 2 } else { 1 };
        writeln!(
            source,
            "\nimpl LoaderConfig for Board {{\n    const BOARDNAME: &'static str = {name:?};"
        )
        .unwrap();
        writeln!(
            source,
            "    const LOADER_ALLOC_RAM: PhysRange = PhysRange::new({:#x}, {:#x});",
            RAM_BASE + u64::SZ_4K,
            RAM_BASE + 9 * u64::SZ_4K
        )
        .unwrap();
        writeln!(source, "    const LOADER_RAM: &'static [PhysRange] = &[PhysRange::new({RAM_BASE:#x}, {ram_end:#x})];").unwrap();
        writeln!(source, "    const SERIAL: SerialConfig = SerialConfig::Pl011(Pl011Config::new(PhysAddr::from({UART:#x}), 24_000_000, SerialBaudrate::B115200));").unwrap();
        source.push_str("    const SHARED_RAM: &'static [PhysRange] = &[\n");
        for (start, end) in shared {
            if start != end {
                writeln!(source, "        PhysRange::new({start:#x}, {end:#x}),").unwrap();
            }
        }
        source.push_str("    ];\n    const CPU_MAP: &'static [CpuMapEntry] = &[\n");
        for (i, cpu) in self.cpus.iter().enumerate() {
            let start = RAM_BASE + i as u64 * stride;
            let end = start + stride;
            let affinity = cpu.mpidr_affinity;
            let group = cpu.core_group;
            writeln!(source, "        CpuMapEntry::new({affinity:#x}, {group}, {domains}, &[PhysRange::new({start:#x}, {end:#x})],").unwrap();
            cpu_devices(&mut source, i, examples);
            source.push_str("        ),\n");
        }
        source.push_str("    ];\n}\n");
        source.push_str(
            "\nmoana_ldr::embed_boot_packages!(env!(\"MOANA_KERNEL_PACKAGE\"), env!(\"MOANA_APP_PACKAGE\"));\n",
        );
        source
    }
}

fn boot_imports(runtime: &str, gic: u8) -> String {
    let range = if gic == 3 || runtime == "moana_ldr" { ", PhysRange" } else { "" };
    format!(
        "// 板型的启动参数。内核和加载器使用相同的中断控制器配置。\n\nuse {runtime}::config::{{BootConfig, CpuCap, GicV{gic}Config, IrqchipConfig, PhysAddr{range}, PsciConduit}};\n"
    )
}

fn write_boot_config(source: &mut String, constants: &[ConstItem]) {
    source.push_str("\nimpl BootConfig for Board {\n");
    for item in constants {
        writeln!(source, "    const {}: {} = {};", item.name, item.value.ty(), item.value).unwrap();
    }
    source.push_str("}\n");
}

fn cpu_devices(source: &mut String, cpu: usize, examples: bool) {
    if cpu != 0 {
        source.push_str("            &[], &[],\n");
        return;
    }
    write!(source, "            &[PhysRange::new({UART:#x}, {:#x})", UART + u64::SZ_4K).unwrap();
    if examples {
        for base in [RTC, FW_CFG] {
            write!(source, ", PhysRange::new({base:#x}, {:#x})", base + u64::SZ_4K).unwrap();
        }
    }
    source.push_str("],\n            &[SpiConfig { intid: 33, trigger: IrqTrigger::Level },");
    if examples {
        source.push_str(" SpiConfig { intid: 34, trigger: IrqTrigger::Level },");
    }
    source.push_str("],\n");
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
            let source = Board::from_qemu(&qemu).unwrap().kernel_source(false);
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
            let IrqchipConfig::GicV3(config) = &board.qemu.target.irqchip else {
                panic!("expected GICv3 for {}", id.name());
            };
            let ranges = &config.redistributors()[..board.cpus.len()];
            assert!(ranges.len() < config.redistributors().len());
            let irqchip = IrqchipConfig::GicV3(GicV3Config::new(config.distributor(), ranges));
            let line =
                format!("    const IRQCHIP: IrqchipConfig = {};", ConstValue::Irqchip(irqchip));
            assert!(board.kernel_source(true).lines().any(|decl| decl == line));
            assert!(board.loader_source(true).lines().any(|decl| decl == line));
        }
    }
}
