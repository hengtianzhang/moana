//! 从经过校验的板型生成配置常量和编译选项。

use std::collections::BTreeMap;

use moa_sizes::Sizes;

use crate::{
    BuildPlan, Capability, ConfigError, ConstItem, ConstValue, CorePlan, Scope, Status, Switch,
};

impl CorePlan {
    /// 该核心组此侧运行库配置 trait 应给出的全部常量；不包含任何板型标识。
    ///
    /// 数值参数在前，能力常量按名称排序在后。凡是已实现且声明了常量的能力都会输出，
    /// 未选择的取 `false`，因此配置 trait 不需要默认值，遗漏会在编译期暴露。
    pub fn constants(self, scope: Scope) -> Vec<ConstItem> {
        let board = self.board();
        let core = self.core();
        let mut items = Vec::new();
        if scope == Scope::Kernel {
            items.push(ConstItem {
                name: "ASID_BITS",
                value: ConstValue::U8(core.parameters.asid_bits),
            });
            // 构建计划已校验对齐不超过 4096，转换不会失败；未声明时取 0。
            let alignment = board
                .parameters
                .dma_cache_alignment_bytes
                .map_or(0, |bytes| usize::try_from(bytes).unwrap_or(usize::MAX));
            items.push(ConstItem {
                name: "DMA_CACHE_ALIGNMENT",
                value: ConstValue::Usize(alignment),
            });
        }
        // 多项能力可共用一个常量，任一项被选择即为 true；按名称排序输出。
        let mut flags: BTreeMap<&'static str, bool> = BTreeMap::new();
        for &capability in Capability::ALL {
            let def = capability.definition();
            if def.status != Status::Implemented {
                continue;
            }
            let implementation = match scope {
                Scope::Kernel => def.kernel,
                Scope::User => def.user,
            };
            let Some(name) = implementation.constant else {
                continue;
            };
            *flags.entry(name).or_default() |= self.has(capability);
        }
        items.extend(
            flags
                .into_iter()
                .map(|(name, selected)| ConstItem { name, value: ConstValue::Bool(selected) }),
        );
        items
    }

    /// 该核心组仅对指定目标生效的 rustflags，宿主工具不继承。
    pub fn rustflags(self, scope: Scope) -> Vec<String> {
        let board = self.board();
        let core = self.core();
        let mut flags: Vec<String> =
            board.build.rustc_args.iter().map(|arg| (*arg).to_owned()).collect();
        flags.extend(board.build.linker_args.iter().map(|arg| format!("-Clink-arg={arg}")));
        let strategies = match scope {
            Scope::Kernel => core.kernel_codegen,
            Scope::User => core.user_codegen,
        };
        for strategy in strategies {
            let definition = strategy.definition();
            if !definition.target_features.is_empty() {
                flags.push(format!("-Ctarget-feature={}", definition.target_features.join(",")));
            }
        }
        flags
    }
}

impl BuildPlan {
    /// 校验运行参数并生成完整 QEMU 板型、拓扑与内存参数。
    /// 内存接受整数及可选的 `K`/`M`/`G`/`T` 后缀（不区分大小写），使用二进制单位。
    /// 无后缀时与 QEMU 一致，按 `MiB` 解释；输出统一为显式 `M` 后缀。
    ///
    /// # Errors
    /// 板型没有 QEMU 配置，或内存格式、容量、CPU 范围、拓扑不满足板型约定时拒绝运行。
    pub fn qemu_args(self, cpus: usize, memory: &str) -> Result<Vec<String>, ConfigError> {
        let board = self.board();
        let qemu = board.qemu.ok_or(ConfigError::NoQemu)?;
        let (digits, unit) = match memory.as_bytes().last() {
            Some(b'K' | b'k') => (&memory[..memory.len() - 1], u64::SZ_1K),
            Some(b'M' | b'm') => (&memory[..memory.len() - 1], u64::SZ_1M),
            Some(b'G' | b'g') => (&memory[..memory.len() - 1], u64::SZ_1G),
            Some(b'T' | b't') => (&memory[..memory.len() - 1], u64::SZ_1T),
            _ => (memory, u64::SZ_1M),
        };
        // `u64::from_str` 接受前导 `+`，这里只允许十进制数字。
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(ConfigError::MemoryRange);
        }
        let bytes = digits
            .parse::<u64>()
            .ok()
            .and_then(|v| v.checked_mul(unit))
            .ok_or(ConfigError::MemoryRange)?;
        if !bytes.is_multiple_of(u64::SZ_1M) {
            return Err(ConfigError::MemoryRange);
        }
        let mib = usize::try_from(bytes / u64::SZ_1M).map_err(|_| ConfigError::MemoryRange)?;
        // 构建计划已完成板型校验，这里只检查运行范围。
        qemu.check_run(cpus, mib)?;
        // 构建计划已校验 QEMU 板型恰好有一个核心组。
        let cpu = board.cores[0].model;
        let switch = |s| if s == Switch::On { "on" } else { "off" };
        let machine = format!(
            "{},gic-version={},secure={},virtualization={},highmem={},its={},iommu={}",
            qemu.machine,
            qemu.gic_version,
            switch(qemu.secure),
            switch(qemu.virtualization),
            switch(qemu.highmem),
            switch(qemu.its),
            qemu.iommu
        );
        let topology = qemu.topology;
        let cores = cpus / (topology.sockets * topology.clusters * topology.threads);
        let smp = format!(
            "cpus={cpus},maxcpus={cpus},sockets={},clusters={},cores={cores},threads={}",
            topology.sockets, topology.clusters, topology.threads
        );
        Ok(vec![
            "-M".into(),
            machine,
            "-cpu".into(),
            cpu.into(),
            "-accel".into(),
            format!("{},thread={}", qemu.accelerator, qemu.tcg_thread),
            "-smp".into(),
            smp,
            "-m".into(),
            format!("{mib}M"),
        ])
    }
}
