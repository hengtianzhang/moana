// SPDX-License-Identifier: Apache-2.0
//! 本核启动和运行期间唯一的全局存储。

use core::ops::Deref;

use moa_boot::BootCpu;
use moa_sync::FakeLock;
use moa_uapi::PhysRange;

use super::scheduler::{DomainSchedule, ReadyQueues, Scheduler};
use crate::arch::DebugSlots;
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
use crate::arch::{FpOwner, Gic, Resume, SpiBank};
use crate::syscall::{AsidPoolEntry, IrqState, SOFTWARE_SLOTS, SoftwareBreakpoint};

/// 本核实现的硬件调试槽，以及当前已启用的槽和单步状态。
#[derive(Debug)]
pub(crate) struct DebugRegisters {
    pub(crate) slots: u32,
    pub(crate) slot_counts: DebugSlots,
    pub(crate) step: bool,
}

/// 切换用户线程时要核对的硬件状态。
#[derive(Debug)]
#[repr(C)]
pub(crate) struct CpuContext {
    pub(crate) active_ttbr0: u64,
    #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
    pub(crate) fp: FpOwner,
    pub(crate) debug: DebugRegisters,
}

/// 当前系统调用的抢占、返回方式和对象调用回复。
#[derive(Debug)]
#[repr(C, align(16))]
pub(crate) struct SyscallState {
    pub(crate) operation_steps: usize,
    pub(crate) preempted: bool,
    pub(crate) restore_registers: bool,
    pub(crate) result: [u64; 5],
    pub(crate) result_len: usize,
}

/// 本核的地址空间登记表、空用户页表和镜像地址换算偏移。
#[derive(Debug)]
#[repr(C, align(16))]
pub(crate) struct VmState {
    pub(crate) asid_pools: [AsidPoolEntry; 128],
    pub(crate) empty_root: u64,
    pub(crate) kimage_voffset: u64,
}

/// 本核中断控制器及各中断号的交付状态。
#[derive(Debug)]
pub(crate) struct Interrupts {
    #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
    pub(crate) gic: Gic,
    pub(crate) lines: &'static mut [*mut IrqState],
    pub(crate) routed_spis: &'static [u32],
}

impl Interrupts {
    pub(crate) fn spi_is_routed(&self, irq: usize) -> bool {
        self.routed_spis[irq / 32] & (1 << (irq % 32)) != 0
    }
}

/// 掉电期间保存的处理器和分发器现场。
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
#[derive(Debug)]
pub(crate) struct PowerState {
    pub(crate) resume: Resume,
    pub(crate) spi_save: &'static mut [SpiBank],
}

/// 加载器交接的处理器列表和本核在其中的索引。
#[derive(Debug)]
pub(crate) struct CpuTopology {
    pub(crate) cpus: &'static [BootCpu],
    pub(crate) cpuid: usize,
    pub(crate) private_ram: &'static [PhysRange],
}

/// 一个处理器核心的内核状态。对象链接只能在本实例独占访问期间修改。
#[derive(Debug)]
#[repr(C, align(64))]
pub(crate) struct KernelState {
    pub(crate) context: CpuContext,
    pub(crate) sched: Scheduler,
    pub(crate) syscall: SyscallState,
    // 快速 IPC 校验 ASID，登记表放在大块 FIFO 数组之前。
    pub(crate) vm: VmState,
    pub(crate) ready: ReadyQueues,
    pub(crate) domains: DomainSchedule,
    pub(crate) irq: Interrupts,
    #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
    pub(crate) power: PowerState,
    pub(crate) topology: CpuTopology,
    pub(crate) software_breakpoints: [SoftwareBreakpoint; SOFTWARE_SLOTS],
}

impl KernelState {
    const fn new() -> Self {
        Self {
            context: CpuContext {
                active_ttbr0: 0,
                #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
                fp: FpOwner::new(),
                debug: DebugRegisters { slots: 0, slot_counts: DebugSlots::NONE, step: false },
            },
            sched: Scheduler::new(),
            syscall: SyscallState {
                operation_steps: 0,
                preempted: false,
                restore_registers: true,
                result: [0; 5],
                result_len: 0,
            },
            vm: VmState {
                asid_pools: [AsidPoolEntry::EMPTY; 128],
                empty_root: 0,
                kimage_voffset: 0,
            },
            ready: ReadyQueues::new(),
            domains: DomainSchedule::new(),
            irq: Interrupts {
                #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
                gic: Gic::new(),
                lines: &mut [],
                routed_spis: &[],
            },
            #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
            power: PowerState { resume: Resume::new(), spi_save: &mut [] },
            topology: CpuTopology { cpus: &[], cpuid: 0, private_ram: &[] },
            software_breakpoints: [const { SoftwareBreakpoint::EMPTY }; SOFTWARE_SLOTS],
        }
    }
}

// 快速交接访问的上下文和就绪摘要同处首行；短系统调用的调度与返回标志在前两行。
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
const _: () = {
    use core::mem::offset_of;

    use moa_align::is_aligned;
    use moa_sizes::Sizes;

    assert!(offset_of!(KernelState, sched.domain) < usize::SZ_64);
    assert!(offset_of!(KernelState, syscall.restore_registers) < usize::SZ_128);
    assert!(
        offset_of!(KernelState, syscall.result) / usize::SZ_64
            == offset_of!(KernelState, syscall.result_len) / usize::SZ_64
    );
    assert!(is_aligned(offset_of!(KernelState, ready.bitmap), usize::SZ_32));
    assert!(is_aligned(offset_of!(KernelState, ready.queues), usize::SZ_16));
    assert!(is_aligned(offset_of!(KernelState, vm.asid_pools), usize::SZ_16));
    assert!(offset_of!(KernelState, vm.asid_pools) < usize::SZ_4K);
};

/// 每核私有的全局存储。物理恢复入口通过此符号定位内嵌的恢复现场。
#[repr(transparent)]
pub(crate) struct KernelGlobal(FakeLock<KernelState>);

impl KernelGlobal {
    pub(crate) const fn new() -> Self {
        Self(FakeLock::new(KernelState::new()))
    }
}

impl Deref for KernelGlobal {
    type Target = FakeLock<KernelState>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

// SAFETY: 每份镜像只由所属核访问，入口屏蔽异常。访问内部状态须遵守 FakeLock 的借用约束。
unsafe impl Sync for KernelGlobal {}

pub(crate) static KERNEL: KernelGlobal = KernelGlobal::new();

#[cfg(test)]
mod tests {
    use moa_sync::FakeLock;

    use super::KernelState;

    impl KernelState {
        pub(crate) const fn test_storage() -> FakeLock<Self> {
            FakeLock::new(Self::new())
        }
    }
}
