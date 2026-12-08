// SPDX-License-Identifier: Apache-2.0
//! 调度域分配和域时间窗口设置。

use moa_time::{Tick, TimeNs};
use moa_uapi::{DomainControlOp, ErrorCode};

use super::Tcb;
use crate::arch;
use crate::config::KernelConfig;
use crate::kernel::{Cap, CapabilityKind, DomainEntry, KernelState};
use crate::syscall::{Invocation, InvocationError, Result};

pub(crate) type DomainControlCap = Cap<{ CapabilityKind::DomainControl }>;

impl KernelState {
    pub(crate) unsafe fn invoke_domain_control<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<()> {
        let operation = DomainControlOp::try_from(request.label)
            .ok_or_else(|| InvocationError::new(ErrorCode::IllegalOperation))?;
        let domain_count = u64::from(self.sched.domains.count);
        // SAFETY: 方法参数和对象种类在状态提交前完整验证。
        unsafe {
            match operation {
                DomainControlOp::Set => {
                    request.require(1, 1)?;
                    let domain = request.word(0);
                    let cap = request.cap(0);
                    if domain >= domain_count || !cap.is_kind(CapabilityKind::Tcb) {
                        return Err(InvocationError::argument(ErrorCode::InvalidArgument, 0));
                    }
                    let thread = cap.pointer::<Tcb>();
                    let pending = (*thread).release_at > self.sched.release.released_through;
                    self.remove_release(thread);
                    self.dequeue_ready(thread);
                    (*thread).domain = domain.truncate();
                    if pending || thread != request.thread {
                        self.enqueue_ready(thread);
                    }
                },
                DomainControlOp::ScheduleConfigure => {
                    request.require(3, 0)?;
                    let index = arch::word_to_usize(request.word(0));
                    let domain = request.word(1);
                    let nanos = TimeNs::from(request.word(2));
                    if index >= self.sched.domains.entries.len() - 1 {
                        return Err(InvocationError::range(
                            0,
                            (self.sched.domains.entries.len() - 2) as u64,
                        ));
                    }
                    if domain >= domain_count {
                        return Err(InvocationError::range(0, domain_count - 1));
                    }
                    if nanos.value() == 0 && (domain != 0 || index == self.sched.domains.start) {
                        return Err(InvocationError::argument(ErrorCode::InvalidArgument, 2));
                    }
                    let duration = Self::nanos_to_ticks::<C>(nanos, true)
                        .ok_or_else(|| InvocationError::argument(ErrorCode::InvalidArgument, 2))?;
                    self.sched.domains.entries[index] =
                        DomainEntry { domain: domain.truncate(), duration };
                },
                DomainControlOp::ScheduleSetStart => {
                    request.require(1, 0)?;
                    let index = arch::word_to_usize(request.word(0));
                    if index >= self.sched.domains.entries.len() {
                        return Err(InvocationError::range(
                            0,
                            (self.sched.domains.entries.len() - 1) as u64,
                        ));
                    }
                    if self.sched.domains.entries[index].duration == Tick::ZERO {
                        return Err(InvocationError::argument(ErrorCode::InvalidArgument, 0));
                    }
                    self.sched.domains.start = index;
                    self.switch_domain(index);
                },
            }
            Ok(())
        }
    }
}
