// SPDX-License-Identifier: Apache-2.0
//! 对象调用的慢路径描述；消息字仍保留在线程现场中。

use core::ptr;

use moa_uapi::{ErrorCode, IpcBuffer, LookupError, MessageInfo};

use super::InvocationError;
use crate::arch;
use crate::kernel::{CSpaceLookup, Cap, CapabilityKind, CapabilitySlot, RawCap};
use crate::object::{Tcb, TcbSlot};

#[derive(Debug)]
pub(crate) struct Invocation {
    pub(crate) thread: *mut Tcb,
    pub(crate) slot: *mut CapabilitySlot,
    pub(crate) label: u64,
    pub(crate) length: usize,
    pub(crate) extra: [*mut CapabilitySlot; 3],
    pub(crate) extra_count: usize,
}

impl Invocation {
    #[inline(always)]
    pub(crate) unsafe fn decode(
        thread: *mut Tcb,
        slot: *mut CapabilitySlot,
    ) -> Result<Self, (u64, LookupError)> {
        // SAFETY: 分发入口保活调用线程及服务槽，用户消息经可读 Frame 能力访问。
        unsafe {
            let info = MessageInfo::from((*thread).frame.user.x[1]);
            let requested = arch::word_to_usize(info.nr_mrs());
            let count = arch::word_to_usize(info.extra_caps());
            let mut request = Self {
                thread,
                slot,
                label: info.label(),
                length: requested.min(4),
                extra: [ptr::null_mut(); 3],
                extra_count: 0,
            };
            if requested > 4 || count != 0 {
                let buffer = (*thread).ipc_buffer(false);
                if !buffer.is_null() {
                    request.length = requested.min(arch::word_to_usize(MessageInfo::MAX_MRS));
                    let cspace = CSpaceLookup::new((*thread).cap(TcbSlot::CSpace));
                    for (index, dest) in request.extra[..count].iter_mut().enumerate() {
                        let address = (*buffer).cap(index).value();
                        *dest = cspace
                            .resolve_cptr(address, false)
                            .map_err(|error| (address, error))?;
                    }
                    request.extra_count = count;
                }
            }
            Ok(request)
        }
    }

    pub(crate) const fn require(&self, words: usize, caps: usize) -> Result<(), InvocationError> {
        if self.length < words || self.extra_count < caps {
            Err(InvocationError::new(ErrorCode::TruncatedMessage))
        } else {
            Ok(())
        }
    }

    /// 非空寄存器传输要求调用线程已绑定具备相应权限的缓冲区。
    pub(crate) unsafe fn register_buffer(
        &self,
        write: bool,
    ) -> Result<*mut IpcBuffer, InvocationError> {
        // SAFETY: 调用方保活发起对象调用的线程。
        let buffer = unsafe { (*self.thread).ipc_buffer(write) };
        if buffer.is_null() {
            Err(InvocationError::new(ErrorCode::TruncatedMessage))
        } else {
            Ok(buffer)
        }
    }

    pub(crate) unsafe fn word(&self, index: usize) -> u64 {
        // SAFETY: 调用方先用 require 验证消息长度，线程及后备 Frame 由内核保活。
        unsafe { (*self.thread).message_word(index) }
    }

    pub(crate) unsafe fn cap(&self, index: usize) -> &RawCap {
        // SAFETY: 调用方先用 require 验证能力数量，附带槽已完成 CSpace 查找。
        unsafe { &(*self.extra[index]).cap }
    }

    /// 按指定类型借用附带能力。
    pub(crate) unsafe fn typed_cap<const KIND: CapabilityKind>(
        &self,
        index: usize,
    ) -> Result<&Cap<KIND>, InvocationError> {
        // SAFETY: 调用方已验证附带能力数量。
        let cap = unsafe { self.cap(index) };
        Cap::checked_from(cap)
            .ok_or_else(|| InvocationError::argument(ErrorCode::InvalidCapability, index as u64))
    }
}
