//! 硬件 affinity 与逻辑 CPU 编号的对应关系。

use crate::config::{CpuMapEntry, LdrConfig};
use crate::cpus::CpuType;

/// 板型 CPU 映射表的只读视图，表项下标是逻辑 CPU 编号。
#[derive(Debug)]
pub(crate) struct CpuMap {
    entries: &'static [CpuMapEntry],
}

impl CpuMap {
    /// 从板型配置的 CPU 表项构造只读映射。
    pub(crate) const fn new<C: LdrConfig>() -> Self {
        Self { entries: C::CPU_MAP }
    }

    /// 根据硬件 affinity 查找逻辑 CPU 编号。
    pub(crate) fn cpuid(&self, affinity: u64) -> Option<usize> {
        self.entries.iter().position(|cpu| cpu.mpidr_affinity == affinity)
    }

    /// 根据逻辑 CPU 编号查找硬件 affinity。
    #[expect(dead_code, reason = "后续加载内核镜像时使用")]
    pub(crate) fn affinity(&self, cpuid: usize) -> Option<u64> {
        self.entries.get(cpuid).map(|cpu| cpu.mpidr_affinity)
    }
}

/// 每个 CPU 在串口初始化后调用一次，打印本核信息并返回逻辑编号。
///
/// # Panics
/// 本核 affinity 不在 [`LdrConfig::CPU_MAP`] 中，或在非目标平台调用时触发。
pub(crate) fn cpus_init_cpu<C: LdrConfig>() -> usize {
    let cpus = CpuMap::new::<C>();
    let aff = this_affinity();
    let cpuid = cpus
        .cpuid(aff)
        .unwrap_or_else(|| panic!("CPU affinity {aff:#010x} is missing from CPU_MAP"));
    println!("CPU{cpuid}: Booted on {aff:#010x}: {}", CpuType::read());
    cpuid
}

/// 读取当前核的 `MPIDR_EL1`，保留 `Aff3` 至 `Aff0` 的原始位位置。
///
/// # Panics
/// 在非 `AArch64` 裸机 `softfloat` 目标调用时触发。
pub(crate) fn this_affinity() -> u64 {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            let mpidr: u64;
            // SAFETY: 加载器在 EL1 运行，此指令只读取当前核的标识寄存器。
            unsafe {
                core::arch::asm!(
                    "mrs {mpidr}, mpidr_el1",
                    mpidr = out(reg) mpidr,
                    options(nomem, nostack, preserves_flags),
                );
            }
            mpidr & 0x0000_00ff_00ff_ffff
        }
        _ => unreachable!("MPIDR_EL1 requires an AArch64 bare-metal softfloat target"),
    }
}
