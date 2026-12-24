// SPDX-License-Identifier: Apache-2.0
//! Description of the slow path for object calls. The message word remains in the thread context.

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
        // SAFETY: Dispatch keeps the calling thread and service slot alive. User messages are
        // accessed via a readable Frame capability.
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
    ///
    /// The thread's `CSpace` and IPC buffer must be valid, and the slot count must be within the
    /// limit specified in the message header.
    pub(super) unsafe fn resolve_caps<C: KernelConfig>(
        thread: *mut Tcb,
        buffer: *mut IpcBuffer,
        slots: &mut [*mut CapabilitySlot],
    ) -> result::Result<(), (u64, LookupError)> {
        // SAFETY: The caller keeps the slot table and IPC buffer alive and has checked the extra
        // capability count.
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
            // One check covers all subsequent reads of message words and extra capabilities.
            arch::speculation_barrier();
            Ok(())
        }
    }

    /// Non-empty register transfer requirements call for the calling thread to be bound to a buffer
    /// with the appropriate privileges.
    pub(crate) unsafe fn register_buffer(&self, write: bool) -> Result<*mut IpcBuffer> {
        // SAFETY: The caller keeps the thread invoking the object method alive.
        let buffer = unsafe { (*self.thread).ipc_buffer(write) };
        if buffer.is_null() {
            Err(InvocationError::new(ErrorCode::TruncatedMessage))
        } else {
            Ok(buffer)
        }
    }

    pub(crate) unsafe fn word(&self, index: usize) -> u64 {
        // SAFETY: The caller checked the message length with require. The kernel keeps the thread
        // and backing Frame alive.
        unsafe {
            if index < 4 {
                (*self.thread).frame.user.x[index + 2]
            } else {
                (*self.buffer).mr(index)
            }
        }
    }

    pub(crate) unsafe fn cap(&self, index: usize) -> &RawCap {
        // SAFETY: The caller first uses require to verify capability count, with slot lookup
        // completed in CSpace.
        unsafe { &(*self.extra[index]).cap }
    }

    /// Borrow with specified type carries a capability.
    pub(crate) unsafe fn typed_cap<const KIND: CapabilityKind>(
        &self,
        index: usize,
    ) -> Result<&Cap<KIND>> {
        // SAFETY: The caller has verified the number of attached capabilities.
        let cap = unsafe { self.cap(index) };
        Cap::checked_from(cap)
            .ok_or_else(|| InvocationError::argument(ErrorCode::InvalidCapability, index as u64))
    }
}
