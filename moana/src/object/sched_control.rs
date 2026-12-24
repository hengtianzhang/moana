// SPDX-License-Identifier: Apache-2.0
//! Scheduling control capability and scheduling context configuration.

use moa_time::{NSEC_PER_SEC, Tick, TimeNs};
use moa_uapi::{ErrorCode, SchedContextFlags, SchedControlOp};

use super::{SchedContext, SchedContextCap};
use crate::arch;
use crate::config::KernelConfig;
use crate::kernel::{Cap, CapabilityKind, KernelState};
use crate::syscall::{Invocation, InvocationError, Result};

pub(crate) type SchedControlCap = Cap<{ CapabilityKind::SchedControl }>;

impl KernelState {
    pub(crate) unsafe fn invoke_sched_control<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<()> {
        if request.label != SchedControlOp::Configure.value() {
            return Err(InvocationError::new(ErrorCode::IllegalOperation));
        }
        request.require(5, 1)?;
        // SAFETY: Message length and attached capability count have been verified.
        unsafe {
            let cap: &SchedContextCap = request.typed_cap(0)?;
            let budget_ns = TimeNs::from(request.word(0));
            let period_ns = TimeNs::from(request.word(1));
            let extra = request.word(2);
            let minimum = TimeNs::from(NSEC_PER_SEC.div_ceil(u64::from(C::COUNTER_FREQUENCY_HZ)));
            let maximum =
                Self::tick_rate::<C>().saturating_ticks_to_nanos_floor(Tick::from(u64::MAX / 4));
            let budget = Self::nanos_to_ticks::<C>(budget_ns, false)
                .filter(|ticks| *ticks != Tick::ZERO)
                .ok_or_else(|| InvocationError::range(minimum.value(), maximum.value()))?;
            if period_ns < budget_ns {
                return Err(InvocationError::range(budget_ns.value(), maximum.value()));
            }
            let period = if period_ns == budget_ns {
                Tick::ZERO
            } else {
                Self::nanos_to_ticks::<C>(period_ns, true)
                    .ok_or_else(|| InvocationError::range(budget_ns.value(), maximum.value()))?
            };
            let max_extra = cap.capacity() - SchedContext::MIN_REFILLS;
            if extra > max_extra {
                return Err(InvocationError::range(0, max_extra));
            }
            let sc = cap.context::<C>();
            let owner = (*sc).owner;
            let preserve = (*sc).refills.is_configured()
                && (!owner.is_null() || !(*sc).notification.is_null() || !(*sc).reply.is_null());
            let badge = request.word(3);
            let flags = request.word(4);
            let deadline = (*sc).refills.configure(
                self.sched.accounted_at,
                budget,
                period,
                arch::word_to_usize(extra + SchedContext::MIN_REFILLS),
                flags & SchedContextFlags::SPORADIC.value() != 0,
                preserve,
            );
            (*sc).badge = badge;
            if !owner.is_null() {
                self.refresh_sc_owner(request.thread, owner, deadline);
            }
            Ok(())
        }
    }
}
