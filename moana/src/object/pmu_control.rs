// SPDX-License-Identifier: Apache-2.0
//! PMU 控制能力的授权、测量范围和事件组校验。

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
        // SAFETY: 分发已匹配 PmuControl 类型。
        let rights = unsafe { PmuControlCap::unchecked_from(&(*request.slot).cap) }.rights();
        if !rights.contains(CapRights::WRITE) {
            return Err(illegal);
        }
        // SAFETY: 调用者持有本核 PMU 配置权限，本核独占相关对象。
        unsafe { self.configure_pmu::<C>(request) }
    }

    unsafe fn configure_pmu<C: KernelConfig>(&mut self, request: &Invocation) -> Result<()> {
        request.require(1, 1)?;
        // SAFETY: 附带槽由本次调用保活。提交配置前核对类型、权限和完整事件组。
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
    // SAFETY: 调用方确认消息包含 MR0。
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
        // SAFETY: 已确认消息包含完整事件组。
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
