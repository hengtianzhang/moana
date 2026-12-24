// SPDX-License-Identifier: Apache-2.0
//! Batch scheduling of cache maintenance and thread restart progress.

use moa_uapi::{ErrorCode, FrameOp};

use crate::arch::{self, Descriptor, TrapFrame};
use crate::config::KernelConfig;
use crate::kernel::{CapabilityKind, KernelState};
use crate::object::Tcb;
use crate::syscall::{InvocationError, Result, invalid_cap};

/// A non-empty virtual interval, validated by the caller via lookup, is entirely contained within a
/// single leaf mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CacheTarget {
    pub(crate) start: u64,
    pub(crate) end: u64,
    pub(crate) entry: Descriptor,
    pub(crate) bits: u32,
    pub(crate) kind: CapabilityKind,
}

/// Save the request, original translation, and end of completed batch only when
/// actual preemption occurs.
#[derive(Debug)]
pub(crate) struct CacheProgress {
    next: u64,
    pc: u64,
    arguments: [u64; 4],
    send_cap: u64,
    syscall: u64,
    ttbr: u64,
    target: CacheTarget,
}

impl CacheProgress {
    pub(crate) const EMPTY: Self = Self {
        next: 0,
        pc: 0,
        arguments: [0; 4],
        send_cap: 0,
        syscall: 0,
        ttbr: 0,
        target: CacheTarget {
            start: 0,
            end: 0,
            entry: Descriptor::from(0),
            bits: 0,
            kind: CapabilityKind::Frame,
        },
    };

    const fn save(&mut self, frame: &TrapFrame, ttbr: u64, target: &CacheTarget, next: u64) {
        let &[cap, info, start, end, ..] = &frame.user.x;
        self.next = next;
        self.pc = frame.syscall_pc();
        self.arguments = [cap, info, start, end];
        self.send_cap = frame.user.x[7];
        self.syscall = frame.user.x[8];
        self.ttbr = ttbr;
        self.target = *target;
    }

    fn matches(&self, frame: &TrapFrame, pc: u64) -> bool {
        self.next != 0
            && self.pc == pc
            && self.arguments == frame.user.x[..4]
            && self.send_cap == frame.user.x[7]
            && self.syscall == frame.user.x[8]
    }

    pub(crate) fn is_restart(&self, frame: &TrapFrame) -> bool {
        self.matches(frame, frame.syscall_pc())
    }

    #[inline(always)]
    pub(crate) const fn pending(&self) -> bool {
        self.next != 0
    }

    pub(crate) const fn kind(&self) -> CapabilityKind {
        self.target.kind
    }

    /// When a fault response or thread control operation modifies a continuation instruction or
    /// parameter, clear the progress.
    pub(crate) fn cancel_if_redirected(&mut self, frame: &TrapFrame) {
        if self.pending() && !self.matches(frame, frame.user.pc) {
            self.clear();
        }
    }

    pub(crate) const fn clear(&mut self) {
        self.next = 0;
    }
}

impl KernelState {
    /// # Safety
    ///
    /// This core must keep the current thread and leaf mapping alive. Local exceptions are masked
    /// on entry. `SINGLE_LINE` requires the entire interval to reside within a single data cache
    /// maintenance stride.
    pub(crate) unsafe fn maintain_cache<C: KernelConfig, const SINGLE_LINE: bool>(
        &mut self,
        thread: *mut Tcb,
        operation: FrameOp,
        target: &CacheTarget,
        target_mmu: impl FnOnce() -> u64,
    ) -> Result<()> {
        if target.entry.device()
            || (operation == FrameOp::InvalidateData && !target.entry.user_writable())
        {
            return Err(InvocationError::new(ErrorCode::IllegalOperation));
        }
        // SAFETY: The caller has validated the root table and the entire segment mapping, and this
        // core maintains exception masking.
        unsafe {
            if !arch::cache_uses_va::<C>(operation) {
                arch::unify_instruction::<C, SINGLE_LINE>(target.start, target.end);
                return Ok(());
            }
            let active_mmu = self.context.active_mmu;
            let target_mmu = target_mmu();
            let switch = target_mmu != active_mmu;
            let mut start = target.start;
            if !SINGLE_LINE && (*thread).cache_progress.pending() {
                let progress = &(*thread).cache_progress;
                if progress.ttbr != target_mmu || progress.target != *target {
                    return Err(invalid_cap(0));
                }
                start = progress.next;
            }
            if switch {
                arch::switch_mmu(target_mmu);
            }
            let result = loop {
                let end = if SINGLE_LINE {
                    target.end
                } else {
                    arch::cache_batch_end::<C>(operation, start, target.end)
                };
                match operation {
                    FrameOp::CleanData => arch::clean_data::<C, SINGLE_LINE>(start, end),
                    FrameOp::InvalidateData => arch::invalidate_data::<C, SINGLE_LINE>(start, end),
                    FrameOp::CleanInvalidateData => {
                        arch::clean_invalidate_data::<C, SINGLE_LINE>(start, end);
                    },
                    FrameOp::UnifyInstruction => {
                        arch::unify_instruction::<C, SINGLE_LINE>(start, end);
                    },
                    _ => unreachable!(),
                }
                if end == target.end {
                    break Ok(());
                }
                if let Err(error) = self.check_preemption::<C>(thread) {
                    (*thread).cache_progress.save(&(*thread).frame, target_mmu, target, end);
                    break Err(error);
                }
                start = end;
            };
            if switch {
                arch::switch_mmu(active_mmu);
            }
            result
        }
    }
}
