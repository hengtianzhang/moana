// SPDX-License-Identifier: Apache-2.0
//! Authorization, measurement range, and event group validation for PMU control capability.

use core::ptr;

use moa_uapi::{CapRights, ErrorCode, PmuContextOp, PmuControlOp, PmuEvent};

use super::{PmuContext, PmuContextCap, Tcb, TcbCap};
use crate::arch::{PmuRegisterState, word_to_usize};
use crate::config::KernelConfig;
use crate::kernel::{Cap, CapabilityKind, KernelState};
use crate::syscall::{Invocation, InvocationError, Result};

pub(crate) type PmuControlCap = Cap<{ CapabilityKind::PmuControl }>;

impl KernelState {
    pub(crate) unsafe fn invoke_pmu_control<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<()> {
        let illegal = InvocationError::new(ErrorCode::IllegalOperation);
        if !C::CPU_CAP.has_pmuv3 || request.label != PmuControlOp::Configure.value() {
            return Err(illegal);
        }
        // SAFETY: Distributing matched PmuControl types.
        let rights = unsafe { PmuControlCap::unchecked_from(&(*request.slot).cap) }.rights();
        if !rights.contains(CapRights::WRITE) {
            return Err(illegal);
        }
        // SAFETY: The caller has permission to configure this core's PMU. This core has exclusive
        // access to the associated objects.
        unsafe { self.configure_pmu::<C>(request) }
    }

    unsafe fn configure_pmu<C: KernelConfig>(&mut self, request: &Invocation) -> Result<()> {
        request.require(1, 1)?;
        // SAFETY: This invocation keeps the extra slot alive. Check type, rights and the full event
        // group before committing the configuration.
        unsafe {
            let cap: &PmuContextCap = request.typed_cap(0)?;
            if !cap.rights().contains(CapRights::WRITE) {
                return Err(InvocationError::argument(ErrorCode::InvalidCapability, 0));
            }
            let context = cap.context::<C>();
            if (*context).running {
                return Err(InvocationError::new(ErrorCode::ResourceBusy));
            }
            let thread = match request.extra_count() {
                1 => ptr::null_mut(),
                2 => {
                    let cap: &TcbCap = request.typed_cap(1)?;
                    let thread = cap.as_raw().pointer::<C, Tcb>();
                    if !(*thread).pmu.is_null() && (*thread).pmu != context {
                        return Err(InvocationError::new(ErrorCode::ResourceBusy));
                    }
                    thread
                },
                _ => return Err(InvocationError::new(ErrorCode::IllegalOperation)),
            };

            let capacity = (*context).capacity();
            let mut events = [PmuEvent::CPU_CYCLES; PmuContextOp::MAX_COUNTERS];
            let len = read_events(&self.context.pmu, request, &mut events[..capacity])?;
            PmuContext::configure(context, thread, &events[..len]);
        }
        Ok(())
    }
}

unsafe fn read_events(
    pmu: &PmuRegisterState,
    request: &Invocation,
    events: &mut [PmuEvent],
) -> Result<usize> {
    // SAFETY: The caller confirms the message contains MR0.
    let declared = unsafe { request.word(0) };
    let max = events.len() as u64;
    if !(1..=max).contains(&declared) {
        return Err(InvocationError::range(1, max));
    }
    let len = word_to_usize(declared);
    request.require(len + 1, 0)?;
    if request.length() != len + 1 {
        return Err(InvocationError::argument(ErrorCode::InvalidArgument, 0));
    }
    let mut programmable = 0;
    for index in 0..len {
        // SAFETY: The message has been verified to contain a complete event group.
        let word = unsafe { request.word(index + 1) };
        let invalid = InvocationError::argument(ErrorCode::InvalidArgument, index as u64 + 1);
        let event = PmuEvent::from(u16::try_from(word).map_err(|_| invalid)?);
        if !pmu.accepts_event(event) || events[..index].contains(&event) {
            return Err(invalid);
        }
        programmable += u8::from(event != PmuEvent::CPU_CYCLES);
        if programmable > pmu.event_counters {
            return Err(invalid);
        }
        events[index] = event;
    }
    Ok(len)
}
