// SPDX-License-Identifier: Apache-2.0
//! PMU 计数上下文、线程关联和计数调用。

use core::mem::size_of;
use core::{ptr, slice};

use moa_uapi::{CapRights, ErrorCode, PmuContextOp, PmuEvent};

use super::Tcb;
use crate::arch::{PMU_CYCLE_COUNTER, word_to_usize};
use crate::config::KernelConfig;
use crate::kernel::{Cap, CapabilityKind, KernelState};
use crate::syscall::{Invocation, InvocationError, Result};

#[derive(Debug)]
pub(crate) struct PmuCounter {
    pub(crate) event: PmuEvent,
    pub(crate) index: u8,
    pub(crate) count: u64,
}

#[repr(C)]
#[derive(Debug)]
pub(crate) struct PmuContext {
    pub(crate) thread: *mut Tcb,
    pub(crate) core: bool,
    len: u8,
    pub(crate) running: bool,
    pub(crate) mask: u32,
    counters: &'static mut [PmuCounter],
}

impl PmuContext {
    pub(crate) const fn bytes(count: usize) -> usize {
        size_of::<Self>() + count * size_of::<PmuCounter>()
    }

    pub(super) const unsafe fn init(address: *mut Self, bytes: usize) {
        let count = (bytes - size_of::<Self>()) / size_of::<PmuCounter>();
        // SAFETY: Retype 已清零独占存储，计数项的所有字段都允许零值。
        unsafe {
            let slots = address.add(1).cast::<PmuCounter>();
            (&raw mut (*address).counters).write(slice::from_raw_parts_mut(slots, count));
        }
    }

    #[inline]
    pub(crate) fn counters(&self) -> &[PmuCounter] {
        &self.counters[..usize::from(self.len)]
    }

    #[inline]
    pub(crate) fn counters_mut(&mut self) -> &mut [PmuCounter] {
        &mut self.counters[..usize::from(self.len)]
    }

    pub(super) const fn capacity(&self) -> usize {
        self.counters.len()
    }

    /// # Safety
    /// 上下文须已停止，事件组须通过校验。调用方须保活并独占上下文和关联线程。
    pub(super) unsafe fn configure(context: *mut Self, thread: *mut Tcb, events: &[PmuEvent]) {
        // SAFETY: 调用方保证新旧线程及上下文有效，目标线程可建立关联。
        unsafe {
            unlink_thread(context);
            (*context).set_events(thread, events);
            if !thread.is_null() {
                (*thread).pmu = context;
            }
        }
    }

    fn set_events(&mut self, thread: *mut Tcb, events: &[PmuEvent]) {
        self.thread = thread;
        self.core = thread.is_null();
        self.len = events.len().truncate();
        let mut mask = 0;
        let mut index = 0;
        for (counter, &event) in self.counters_mut().iter_mut().zip(events) {
            counter.index = if event == PmuEvent::CPU_CYCLES {
                PMU_CYCLE_COUNTER
            } else {
                let next = index;
                index += 1;
                next
            };
            counter.event = event;
            counter.count = 0;
            mask |= 1 << counter.index;
        }
        self.mask = mask;
    }

    pub(crate) const fn can_start(&self) -> bool {
        self.len != 0 && (self.core || !self.thread.is_null())
    }
}

pub(crate) type PmuContextCap = Cap<{ CapabilityKind::PmuContext }>;

impl PmuContextCap {
    #[inline(always)]
    pub(crate) const fn context<C: KernelConfig>(&self) -> *mut PmuContext {
        self.as_raw().pointer::<C, _>()
    }
}

impl KernelState {
    pub(crate) unsafe fn detach_pmu(&mut self, context: *mut PmuContext) {
        // SAFETY: 本核在销毁任一对象前停止计数、解除双方链接。
        unsafe {
            self.context.pmu.stop(context);
            unlink_thread(context);
        }
    }

    pub(crate) unsafe fn invoke_pmu<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<()> {
        let illegal = InvocationError::new(ErrorCode::IllegalOperation);
        if !C::CPU_CAP.has_pmuv3 {
            return Err(illegal);
        }
        let op = PmuContextOp::try_from(request.label).ok_or(illegal)?;
        let right = if op == PmuContextOp::Read { CapRights::READ } else { CapRights::WRITE };
        let words = usize::from(op == PmuContextOp::Read);
        request.require(words, 0)?;
        if request.length() != words || request.extra_count() != 0 {
            return Err(illegal);
        }
        // SAFETY: 分发已匹配 PmuContext 类型，本核保活所有关联对象。
        unsafe {
            let cap = PmuContextCap::unchecked_from(&(*request.slot).cap);
            if !cap.rights().contains(right) {
                return Err(illegal);
            }
            let context = cap.context::<C>();
            if (*context).len == 0 {
                return Err(illegal);
            }
            match op {
                PmuContextOp::Start => {
                    self.context.pmu.start(context)?;
                    self.syscall.restore_registers |= (*context).thread == request.thread;
                },
                PmuContextOp::Stop => self.context.pmu.stop(context),
                PmuContextOp::Read => {
                    let len = u64::from((*context).len);
                    if request.word(0) < len {
                        return Err(InvocationError::argument(ErrorCode::InvalidArgument, 0));
                    }
                    let buffer = &mut *request.register_buffer(true)?;
                    self.context
                        .pmu
                        .write_counts(context, &mut buffer.msg[..2 * word_to_usize(len)]);
                    self.syscall.set_word_reply(len);
                },
            }
        }
        Ok(())
    }
}

unsafe fn unlink_thread(context: *mut PmuContext) {
    // SAFETY: 两端对象由本核保活且独占。
    unsafe {
        let thread = (*context).thread;
        if !thread.is_null() {
            (*thread).pmu = ptr::null_mut();
            (*context).thread = ptr::null_mut();
        }
    }
}
