// SPDX-License-Identifier: Apache-2.0
//! 对象调用的慢路径描述；消息字仍保留在线程现场中。

use core::{ptr, result};

use moa_uapi::{ErrorCode, IpcBuffer, LookupError, MessageInfo};

use super::{InvocationError, Result};
use crate::arch;
use crate::config::KernelConfig;
use crate::kernel::{CSpaceLookup, Cap, CapabilityKind, CapabilitySlot, ExtraCaps, RawCap};
use crate::object::{Tcb, TcbSlot};

#[derive(Debug)]
pub(crate) struct Invocation {
    pub(crate) thread: *mut Tcb,
    pub(crate) slot: *mut CapabilitySlot,
    pub(crate) label: u64,
    pub(crate) extra: ExtraCaps,
    buffer: *const IpcBuffer,
    length: u8,
    extra_count: u8,
}

impl Invocation {
    #[inline(always)]
    pub(crate) unsafe fn decode<C: KernelConfig>(
        thread: *mut Tcb,
        slot: *mut CapabilitySlot,
    ) -> result::Result<Self, (u64, LookupError)> {
        // SAFETY: 分发入口保活调用线程及服务槽，用户消息经可读 Frame 能力访问。
        unsafe {
            let info = MessageInfo::from((*thread).frame.user.x[1]);
            let requested = arch::word_to_usize(info.nr_mrs());
            let count = arch::word_to_usize(info.extra_caps());
            let mut request = Self {
                thread,
                slot,
                label: info.label(),
                extra: ExtraCaps::default(),
                buffer: ptr::null(),
                length: requested.min(4).truncate(),
                extra_count: 0,
            };
            if requested > 4 || count != 0 {
                let buffer = (*thread).ipc_buffer(false);
                if !buffer.is_null() {
                    request.buffer = buffer;
                    request.length =
                        requested.min(arch::word_to_usize(MessageInfo::MAX_MRS)).truncate();
                    if count != 0 {
                        Self::resolve_caps::<C>(thread, buffer, &mut request.extra[..count])?;
                        request.extra_count = count.truncate();
                    }
                }
            }
            Ok(request)
        }
    }

    /// # Safety
    /// 线程的 `CSpace` 和 IPC buffer 须有效，槽数须在消息头限制内。
    pub(super) unsafe fn resolve_caps<C: KernelConfig>(
        thread: *mut Tcb,
        buffer: *mut IpcBuffer,
        slots: &mut [*mut CapabilitySlot],
    ) -> result::Result<(), (u64, LookupError)> {
        // SAFETY: 调用方保活槽表和 IPC buffer，并校验了附带能力数量。
        unsafe {
            let cspace = CSpaceLookup::<C>::new((*thread).cap(TcbSlot::CSpace));
            for (index, dest) in slots.iter_mut().enumerate() {
                let address = (*buffer).cap(index).value();
                *dest = cspace.resolve_cptr(address, false).map_err(|error| (address, error))?;
            }
            Ok(())
        }
    }

    pub(crate) const fn length(&self) -> usize {
        self.length as usize
    }

    pub(crate) const fn extra_count(&self) -> usize {
        self.extra_count as usize
    }

    #[inline(always)]
    pub(crate) fn require(&self, words: usize, caps: usize) -> Result<()> {
        if self.length() < words || self.extra_count() < caps {
            Err(InvocationError::new(ErrorCode::TruncatedMessage))
        } else {
            // 一次校验覆盖后续读取的消息字及附带能力。
            arch::speculation_barrier();
            Ok(())
        }
    }

    /// 非空寄存器传输要求调用线程已绑定具备相应权限的缓冲区。
    pub(crate) unsafe fn register_buffer(&self, write: bool) -> Result<*mut IpcBuffer> {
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
        unsafe {
            if index < 4 {
                (*self.thread).frame.user.x[index + 2]
            } else {
                (*self.buffer).mr(index)
            }
        }
    }

    pub(crate) unsafe fn cap(&self, index: usize) -> &RawCap {
        // SAFETY: 调用方先用 require 验证能力数量，附带槽已完成 CSpace 查找。
        unsafe { &(*self.extra[index]).cap }
    }

    /// 按指定类型借用附带能力。
    pub(crate) unsafe fn typed_cap<const KIND: CapabilityKind>(
        &self,
        index: usize,
    ) -> Result<&Cap<KIND>> {
        // SAFETY: 调用方已验证附带能力数量。
        let cap = unsafe { self.cap(index) };
        Cap::checked_from(cap)
            .ok_or_else(|| InvocationError::argument(ErrorCode::InvalidCapability, index as u64))
    }
}
