//! 根据目标构建计划生成 QEMU 加载器和内核配置。

use std::fmt::Write as _;
use std::io;

use moa_align::{align_down, align_up};
use moa_sizes::Sizes;
use moaqemu::Qemu;
use moatargets::{ConstItem, CorePlan, Cpu, LoaderPlan, LoaderRequirements, Scope, TargetId};

const RAM_BASE: u64 = Qemu::KERNEL_LOAD_ADDRESS - u64::SZ_512K;
const UART: u64 = 0x0900_0000;
const RTC: u64 = 0x0901_0000;
const FW_CFG: u64 = 0x0902_0000;

/// 导出示例未固定目标时，按示例要求选择 QEMU 配置。
pub(crate) const fn default_target(example: &str) -> TargetId {
    match example.as_bytes() {
        b"cpu_suspend_light" | b"cpu_suspend_deep" | b"irq_uart" => TargetId::QemuVirtCortexA53Up,
        b"shared_memory" | b"cpu_hotplug" => TargetId::QemuVirtCortexA53,
        _ => TargetId::DEFAULT,
    }
}

pub(crate) struct Board {
    pub(crate) qemu: Qemu,
    pub(crate) core: CorePlan,
    pub(crate) loader: LoaderPlan,
    pub(crate) cpus: Vec<Cpu>,
    pub(crate) memory_mib: usize,
}

impl Board {
    pub(crate) fn new(target: TargetId, example: Option<&str>) -> io::Result<Self> {
        let plan = target.build_plan().map_err(io::Error::other)?;
        let qemu = Qemu::for_target(target).ok_or_else(|| {
            io::Error::other(format!("no QEMU board configuration for {}", target.name()))
        })?;
        let core = plan
            .core_groups()
            .next()
            .ok_or_else(|| io::Error::other("target has no core group"))?;
        let cpu_count = if uses_rtc(example) { 1 } else { qemu.cpus.default };
        if matches!(example, Some("shared_memory" | "cpu_hotplug")) && cpu_count < 2 {
            return Err(io::Error::other("this example needs at least two CPUs"));
        }
        let memory_mib = if example == Some("vm_mapping") && qemu.memory_mib.contains(4096) {
            4096
        } else {
            qemu.memory_mib.default
        };
        qemu.validate_run(cpu_count, memory_mib).map_err(io::Error::other)?;
        let cpus: Vec<_> = qemu
            .cpu_topology(cpu_count)
            .map_err(io::Error::other)?
            .map(|(_, _, cpu)| cpu)
            .collect();
        let affinities: Vec<_> = cpus.iter().map(|cpu| cpu.mpidr_affinity).collect();
        let loader = qemu
            .target
            .loader_plan(&affinities, LoaderRequirements::default())
            .map_err(io::Error::other)?;
        Ok(Self { qemu, core, loader, cpus, memory_mib })
    }

    pub(crate) fn kernel_source(&self, example: Option<&str>) -> String {
        let suspend = match example {
            Some("cpu_suspend_light") => Some(("light", 0)),
            Some("cpu_suspend_deep") => Some(("deep", 1 << 16)),
            _ => None,
        };
        let mut source = boot_imports("moana", self.qemu.target.irqchip.version());
        source.push_str("use moana::config::KernelConfig;\n");
        if suspend.is_some() {
            source.push_str(
                "use moa_time::Tick;\nuse moana::config::{SuspendConfig, SuspendState};\n",
            );
        }
        write_boot_config(&mut source, &self.core.constants(Scope::Kernel));
        source.push_str("\nimpl KernelConfig for Board {\n    const TIMER_INTID: u16 = 27;\n");
        if let Some((state, parameter)) = suspend {
            writeln!(
                source,
                "\n    const SUSPEND: SuspendConfig = SuspendConfig {{\n        {state}: Some(SuspendState {{\n            parameter: {parameter},\n            exit_ticks: Tick::ZERO,\n            timer_wakes: false,\n            quiesce_gic: false,\n            save_distributor: false,\n        }}),\n        ..SuspendConfig::NONE\n    }};",
            ).unwrap();
        }
        source.push_str("}\n");
        source
    }

    pub(crate) fn loader_source(&self, example: Option<&str>, app_bytes: u64) -> String {
        let mut source = boot_imports("moana_ldr", self.qemu.target.irqchip.version());
        source.push_str("use moana_ldr::config::{CpuMapEntry, IrqTrigger, LoaderConfig, Pl011Config, SerialBaudrate, SerialConfig, SpiConfig};\n");
        write_boot_config(&mut source, self.loader.constants());
        let ram_end = RAM_BASE + self.memory_mib as u64 * u64::SZ_1M;
        let cpu_count = self.cpus.len() as u64;
        let console_start = if example.is_some() {
            ram_end - u64::SZ_4K - cpu_count * u64::SZ_16K
        } else {
            ram_end
        };
        let app_end = if app_bytes == 0 { console_start } else { console_start - u64::SZ_4K };
        let app_start = app_end - align_up(app_bytes, u64::SZ_4K);
        let scratch = match example {
            Some("untyped" | "shared_memory" | "ipi" | "cpu_hotplug") => u64::SZ_64K,
            Some("vm_mapping") if self.memory_mib >= 3072 => u64::SZ_1G,
            _ => 0,
        };
        let scratch_end = match scratch {
            u64::SZ_1G => align_down(app_start - u64::SZ_4K, u64::SZ_1G),
            0 => app_start,
            _ => app_start - u64::SZ_4K,
        };
        let scratch_start = scratch_end - scratch;
        let stride = align_down((scratch_start - RAM_BASE) / cpu_count, u64::SZ_2M);
        let name = self.qemu.target.name;
        let domains = if example == Some("sched_domains") { 2 } else { 1 };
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
        for (start, end) in
            [(app_start, app_end), (scratch_start, scratch_end), (console_start, ram_end)]
        {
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
            cpu_devices(&mut source, i, example);
            source.push_str("        ),\n");
        }
        source.push_str("    ];\n}\n");
        source
    }
}

const fn uses_rtc(example: Option<&str>) -> bool {
    match example {
        Some(name) => matches!(name.as_bytes(), b"cpu_suspend_light" | b"cpu_suspend_deep"),
        None => false,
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

fn cpu_devices(source: &mut String, cpu: usize, example: Option<&str>) {
    if cpu != 0 {
        source.push_str("            &[], &[],\n");
        return;
    }
    write!(source, "            &[PhysRange::new({UART:#x}, {:#x})", UART + u64::SZ_4K).unwrap();
    let rtc = uses_rtc(example);
    let extra = match example {
        Some("untyped" | "vm_mapping" | "cache") => Some(FW_CFG),
        _ if rtc => Some(RTC),
        _ => None,
    };
    if let Some(base) = extra {
        write!(source, ", PhysRange::new({base:#x}, {:#x})", base + u64::SZ_4K).unwrap();
    }
    source.push_str("],\n            &[SpiConfig { intid: 33, trigger: IrqTrigger::Level },");
    if rtc {
        source.push_str(" SpiConfig { intid: 34, trigger: IrqTrigger::Level },");
    }
    source.push_str("],\n");
}
