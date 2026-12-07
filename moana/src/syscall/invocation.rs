// SPDX-License-Identifier: Apache-2.0
//! 对象调用的慢路径描述；消息字仍保留在线程现场中。

use core::ptr;

use moa_uapi::{ErrorCode, LookupError, MessageInfo};

use super::InvocationError;
use crate::kernel::{CapabilityKind, CapabilitySlot, RawCap, lookup_address, root_lookup};
use crate::object::{Tcb, TcbSlot};
use crate::{arch, kernel};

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
                    let root = (*thread).cap(TcbSlot::CSpace);
                    let lookup = root_lookup(root);
                    for (index, dest) in request.extra[..count].iter_mut().enumerate() {
                        let address = kernel::load_word(&raw mut (*buffer).caps_or_badges[index]);
                        *dest = match lookup(address) {
                            Some(slot) => slot.as_ptr(),
                            None => lookup_address(root, address, false)
                                .map_err(|error| (address, error))?,
                        };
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

    pub(crate) unsafe fn word(&self, index: usize) -> u64 {
        // SAFETY: 调用方先用 require 验证消息长度，线程及后备 Frame 由内核保活。
        unsafe { (*self.thread).message_word(index) }
    }

    pub(crate) unsafe fn cap(&self, index: usize) -> &RawCap {
        // SAFETY: 调用方先用 require 验证能力数量，附带槽已完成 CSpace 查找。
        unsafe { &(*self.extra[index]).cap }
    }

    /// 首个附带能力须为对应的未配置对象。
    pub(crate) unsafe fn unconfigured_cap(
        &self,
        unconfigured: CapabilityKind,
        configured: CapabilityKind,
    ) -> Result<&RawCap, InvocationError> {
        // SAFETY: 调用者已经验证请求至少携带一个能力。
        let cap = unsafe { self.cap(0) };
        let kind = cap.kind();
        if kind == unconfigured {
            Ok(cap)
        } else if kind == configured {
            Err(InvocationError::new(ErrorCode::IllegalOperation))
        } else {
            Err(InvocationError::argument(ErrorCode::InvalidCapability, 0))
        }
    }
}
