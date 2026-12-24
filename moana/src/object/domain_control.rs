// SPDX-License-Identifier: Apache-2.0
//! Scheduling domain allocation and domain time window configuration.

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
        let domain_count = self.sched.domains.entries.len() as u64;
        // SAFETY: Method parameters and object types are fully validated before state submission.
        unsafe {
            match operation {
                DomainControlOp::Set => {
                    request.require(1, 1)?;
                    let domain = request.word(0);
                    let cap = request.cap(0);
                    if domain >= domain_count || !cap.is_kind(CapabilityKind::Tcb) {
                        return Err(InvocationError::argument(ErrorCode::InvalidArgument, 0));
                    }
                    let thread = cap.pointer::<C, Tcb>();
                    self.set_thread_domain(request.thread, thread, domain.truncate());
                },
                DomainControlOp::ScheduleConfigure => {
                    request.require(3, 0)?;
                    let index = arch::word_to_usize(request.word(0));
                    let domain = request.word(1);
                    let nanos = TimeNs::from(request.word(2));
                    if index >= self.sched.domains.entries.len() {
                        return Err(InvocationError::range(0, domain_count - 1));
                    }
                    if domain >= domain_count {
                        return Err(InvocationError::range(0, domain_count - 1));
                    }
                    if nanos.value() == 0 {
                        if domain != 0 || index == self.sched.domains.start {
                            return Err(InvocationError::argument(ErrorCode::InvalidArgument, 2));
                        }
                        self.sched.domains.entries[index] = DomainEntry::EMPTY;
                        return Ok(());
                    }
                    let duration = Self::nanos_to_ticks::<C>(nanos, true)
                        .ok_or(InvocationError::argument(ErrorCode::InvalidArgument, 2))?;
                    self.sched.domains.entries[index] =
                        DomainEntry { domain: domain.truncate(), duration };
                },
                DomainControlOp::ScheduleSetStart => {
                    request.require(1, 0)?;
                    let index = arch::word_to_usize(request.word(0));
                    let Some(entry) = self.sched.domains.entries.get(index) else {
                        return Err(InvocationError::range(0, domain_count - 1));
                    };
                    let domain = entry.domain;
                    let duration = entry.duration;
                    if duration == Tick::ZERO {
                        return Err(InvocationError::argument(ErrorCode::InvalidArgument, 0));
                    }
                    self.sched.domains.start = index;
                    self.switch_domain(index, domain, duration);
                },
            }
            Ok(())
        }
    }
}
