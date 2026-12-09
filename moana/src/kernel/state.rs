// SPDX-License-Identifier: Apache-2.0
//! 本核启动和运行期间唯一的全局存储。

use core::ops::Deref;

use moa_boot::BootCpu;
use moa_sync::FakeLock;

use super::irq::Interrupts;
use super::sched::Scheduler;
use super::vm::VmState;
use crate::arch::{DebugRegisterState, FpRegisterState, PowerState};
use crate::syscall::SyscallState;

/// 切换用户线程时要核对的硬件状态。
#[derive(Debug)]
#[repr(C)]
pub(crate) struct CpuContext {
    pub(crate) active_mmu: u64,
    pub(crate) fp: FpRegisterState,
    pub(crate) debug: DebugRegisterState,
}

impl CpuContext {
    const fn new() -> Self {
        Self { active_mmu: 0, fp: FpRegisterState::new(), debug: DebugRegisterState::new() }
    }
}

#[derive(Debug)]
pub(crate) struct CpuTopology {
    /// 按逻辑核号索引的常驻 CPU 启动记录。
    pub(crate) cpus: &'static [BootCpu],
}

impl CpuTopology {
    const fn new() -> Self {
        Self { cpus: &[] }
    }
}

/// 一个处理器核心的内核状态。对象链接只能在本实例独占访问期间修改。
#[derive(Debug)]
#[repr(C, align(64))]
pub(crate) struct KernelState {
    pub(crate) context: CpuContext,
    pub(crate) sched: Scheduler,
    pub(crate) syscall: SyscallState,
    pub(crate) vm: VmState,
    pub(crate) irq: Interrupts,
    pub(crate) power: PowerState,
    pub(crate) topology: CpuTopology,
    pub(crate) cpuid: usize,
    pub(crate) kimage_voffset: u64,
}

impl KernelState {
    const fn new() -> Self {
        Self {
            context: CpuContext::new(),
            sched: Scheduler::new(),
            syscall: SyscallState::new(),
            vm: VmState::new(),
            irq: Interrupts::new(),
            power: PowerState::new(),
            topology: CpuTopology::new(),
            cpuid: 0,
            kimage_voffset: 0,
        }
    }
}

/// 每核私有的内核状态存储。
#[repr(transparent)]
pub(crate) struct KernelGlobal(FakeLock<KernelState>);

impl Deref for KernelGlobal {
    type Target = FakeLock<KernelState>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

// SAFETY: 每份镜像只由所属核访问，入口屏蔽异常。访问内部状态须遵守 FakeLock 的借用约束。
unsafe impl Sync for KernelGlobal {}

/// 本核的全局存储。物理恢复入口通过此符号定位内嵌的恢复现场。
pub(crate) static KERNEL: KernelGlobal = KernelGlobal(FakeLock::new(KernelState::new()));

#[cfg(test)]
mod tests {
    use super::KernelState;

    impl KernelState {
        pub(crate) const fn test_storage() -> Self {
            Self::new()
        }
    }
}
