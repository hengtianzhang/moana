// SPDX-License-Identifier: Apache-2.0
//! 调度控制能力及调度上下文配置。

use moa_time::{NSEC_PER_SEC, Tick, TimeNs};
use moa_uapi::{ErrorCode, SchedContextFlags, SchedControlOp};

use super::SchedContext;
use crate::arch;
use crate::config::KernelConfig;
use crate::kernel::{CapabilityKind, KernelState};
use crate::syscall::{Invocation, InvocationError};

impl KernelState {
    pub(crate) unsafe fn invoke_sched_control<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<(), InvocationError> {
        if request.label != SchedControlOp::Configure.value() {
            return Err(InvocationError::new(ErrorCode::IllegalOperation));
        }
        request.require(5, 1)?;
        // SAFETY: 消息长度和附带能力数已检查。
        unsafe {
            let cap = request.cap(0);
            if !cap.is_kind(CapabilityKind::SchedContext) {
                return Err(InvocationError::argument(ErrorCode::InvalidCapability, 0));
            }
            let budget_ns = TimeNs::from(request.word(0));
            let period_ns = TimeNs::from(request.word(1));
            let extra = request.word(2);
            let minimum = TimeNs::from(NSEC_PER_SEC.div_ceil(u64::from(C::COUNTER_FREQUENCY_HZ)));
            let maximum = Self::tick_rate::<C>()
                .ticks_to_nanos_floor(Tick::from(u64::MAX / 4))
                .unwrap_or(TimeNs::from(u64::MAX));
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
            let max_extra = cap.data() - SchedContext::MIN_REFILLS;
            if extra > max_extra {
                return Err(InvocationError::range(0, max_extra));
            }
            let sc = cap.pointer::<SchedContext>();
            let preserve = (*sc).refills.is_configured()
                && (!(*sc).owner.is_null()
                    || !(*sc).notification.is_null()
                    || !(*sc).reply.is_null());
            let badge = request.word(3);
            let flags = request.word(4);
            (*sc).refills.configure(
                self.sched.accounted_at,
                budget,
                period,
                arch::word_to_usize(extra + SchedContext::MIN_REFILLS),
                preserve,
            );
            (*sc).badge = badge;
            (*sc).refills.set_sporadic(flags & SchedContextFlags::SPORADIC.value() != 0);
            self.refresh_sc(request.thread, sc);
            Ok(())
        }
    }
}
