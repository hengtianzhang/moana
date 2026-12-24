// SPDX-License-Identifier: Apache-2.0
//! This core's global storage during boot and runtime.

use core::ops::Deref;

use moa_boot::BootCpu;
use moa_sync::FakeLock;

use super::irq::Interrupts;
use super::sched::Scheduler;
use super::vm::VmState;
use crate::arch::{
    DebugRegisterState, ErrataState, FpRegisterState, PmuRegisterState, PowerState, Timer,
};
use crate::syscall::SyscallState;

/// Hardware state to verify when switching user threads.
#[derive(Debug)]
#[repr(C)]
pub(crate) struct CpuContext {
    pub(crate) active_mmu: u64,
    pub(crate) fp: FpRegisterState,
    pub(crate) debug: DebugRegisterState,
    pub(crate) timer: Timer,
    pub(crate) pmu: PmuRegisterState,
}

impl CpuContext {
    const fn new() -> Self {
        Self {
            active_mmu: 0,
            fp: FpRegisterState::new(),
            debug: DebugRegisterState::new(),
            timer: Timer::new(),
            pmu: PmuRegisterState::new(),
        }
    }
}

#[derive(Debug)]
pub(crate) struct CpuTopology {
    /// Permanent CPU start records indexed by logical core ID.
    pub(crate) cpus: &'static [BootCpu],
}

impl CpuTopology {
    const fn new() -> Self {
        Self { cpus: &[] }
    }
}

/// Kernel state for a processor core. Object linkage can only be modified during exclusive access
/// of this instance.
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
    pub(crate) cpuid: u32,
    pub(crate) errata: ErrataState,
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
            errata: ErrataState::new(),
        }
    }

    #[inline(always)]
    pub(crate) const fn cpuid(&self) -> usize {
        self.cpuid as usize
    }
}

/// Per-core private kernel state storage.
#[repr(transparent)]
pub(crate) struct KernelGlobal(FakeLock<KernelState>);

impl Deref for KernelGlobal {
    type Target = FakeLock<KernelState>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

// SAFETY: Each image is accessible only by its associated core, with entry-point exception masking.
// Access to internal state must comply with FakeLock borrowing constraints.
unsafe impl Sync for KernelGlobal {}

/// The physical resume entry uses this symbol to find the core's saved context.
pub(crate) static KERNEL: KernelGlobal = KernelGlobal(FakeLock::new(KernelState::new()));

#[cfg(test)]
mod tests {
    extern crate std;

    use core::mem;
    use std::boxed::Box;

    use super::KernelState;
    use crate::kernel::{DomainEntry, ReadyDomain, ReadyQueues};

    impl KernelState {
        pub(crate) fn test_storage() -> Self {
            const DOMAINS: usize = 2;
            const EMPTY_READY: ReadyDomain = {
                // SAFETY: The bitmap and empty pointers in the ready domain are
                // both represented as zero.
                unsafe { mem::zeroed() }
            };
            let storage = Box::leak(Box::new([const { EMPTY_READY }; DOMAINS]));
            let entries = Box::leak(Box::new([DomainEntry::EMPTY; DOMAINS]));
            let mut kernel = Self::new();
            // SAFETY: This test exclusively occupies the resident ready domain, the
            // array is zeroed and aligned.
            kernel.sched.ready =
                unsafe { ReadyQueues::from_storage(storage.as_mut_ptr(), DOMAINS) };
            kernel.sched.domains.init_entries(entries);
            kernel
        }
    }
}
