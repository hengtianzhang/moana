// SPDX-License-Identifier: Apache-2.0
//! Message words with attached capability transfer, preserving register prefix and
//! single-receive slot semantics.

use core::ptr::{self, NonNull};

use moa_uapi::{Badge, CapRights, IpcBuffer, MessageInfo};

use crate::arch;
use crate::config::KernelConfig;
use crate::kernel::{CSpaceLookup, CapabilitySlot, KernelState, resolve_slot_at_depth};
use crate::object::{Endpoint, EndpointCap, Tcb, TcbSlot};

pub(crate) type ExtraCaps = [*mut CapabilitySlot; arch::word_to_usize(MessageInfo::MAX_EXTRA_CAPS)];

/// The IPC buffer and its parsed slots read at the entry point are for immediate
/// delivery within the same call.
#[repr(C)]
pub(crate) struct ResolvedExtraCaps {
    pub(crate) slots: ExtraCaps,
    pub(crate) source: NonNull<IpcBuffer>,
}

impl KernelState {
    /// Only overwrite the register message words actually received by the receiver, preserving the
    /// remaining register context.
    #[inline(always)]
    pub(crate) unsafe fn copy_message_registers(sender: *mut Tcb, receiver: *mut Tcb, length: u64) {
        // SAFETY: The sender and receiver are distinct threads. The caller limits the length to
        // zero through four words.
        unsafe {
            let src = ptr::addr_of!((*sender).frame.user.x[2]);
            let dst = ptr::addr_of_mut!((*receiver).frame.user.x[2]);
            match length {
                4 => ptr::copy_nonoverlapping(src, dst, 4),
                3 => ptr::copy_nonoverlapping(src, dst, 3),
                2 => ptr::copy_nonoverlapping(src, dst, 2),
                1 => ptr::copy_nonoverlapping(src, dst, 1),
                _ => {},
            }
        }
    }

    /// Passing the tail of a message exceeding four register words.
    #[inline(never)]
    pub(crate) unsafe fn transfer_buffered(
        sender: *mut Tcb,
        receiver: *mut Tcb,
        requested: u64,
    ) -> u64 {
        // SAFETY: This core keeps both threads and their buffers alive throughout the transfer.
        unsafe {
            let source = (*sender).ipc_buffer(false);
            if source.is_null() {
                return 4;
            }
            let target = (*receiver).ipc_buffer(true);
            if target.is_null() {
                return 4;
            }
            Self::copy_buffer_words(source, target, requested)
        }
    }

    /// Copy the tail of a long message and return the actual delivery length in registers.
    /// Two linear addresses are either identical or non-overlapping, and both are aligned to the
    /// full buffer size.
    /// The caller must provide two valid buffers and a request length greater than four.
    #[inline]
    unsafe fn copy_buffer_words(
        source: *mut IpcBuffer,
        target: *mut IpcBuffer,
        requested: u64,
    ) -> u64 {
        let length = requested.min(MessageInfo::MAX_MRS);
        if source != target {
            // SAFETY: Message ranges are valid at both ends. Different
            // aligned buffers do not overlap.
            unsafe {
                let from = (&raw const (*source).msg).cast::<u64>().add(4);
                let to = (&raw mut (*target).msg).cast::<u64>().add(4);
                if length == 5 {
                    to.write(from.read());
                } else {
                    let count =
                        arch::mask_index_for_speculation(length - 4, MessageInfo::MAX_MRS - 3);
                    ptr::copy_nonoverlapping(from, to, arch::word_to_usize(count));
                }
            }
        }
        length
    }

    pub(super) unsafe fn deliver<C: KernelConfig>(
        sender: *mut Tcb,
        receiver: *mut Tcb,
        endpoint: *mut Endpoint,
        badge: u64,
        rights: CapRights,
        mut extra: Option<&ResolvedExtraCaps>,
    ) {
        // SAFETY: Both threads are valid. The kernel keeps the backing Frame capability alive.
        unsafe {
            if (*sender).fault.is_pending() {
                Self::deliver_fault(sender, receiver, badge);
                return;
            }
            let info = MessageInfo::from((*sender).frame.user.x[1]);
            let requested = info.nr_mrs();
            Self::copy_message_registers(sender, receiver, requested.min(4));
            if info.extra_caps() == 0 {
                let length = if requested > 4 {
                    Self::transfer_buffered(sender, receiver, requested)
                } else {
                    requested
                };
                let delivered = MessageInfo::new(info.label(), length);
                (*receiver).frame.user.x[0] = badge;
                (*receiver).frame.user.x[1] = delivered.value();
                return;
            }
            let source = if let Some(extra) = extra {
                extra.source.as_ptr()
            } else {
                (*sender).ipc_buffer(false)
            };
            let target = (*receiver).ipc_buffer(true);
            let has_buffers = !source.is_null() && !target.is_null();
            let length = if requested <= 4 {
                requested
            } else if has_buffers {
                Self::copy_buffer_words(source, target, requested)
            } else {
                4
            };
            let mut unwrapped = 0;
            let mut processed = 0;
            let mut installed = false;
            if has_buffers && rights.contains(CapRights::GRANT) {
                let mut cspace = None;
                for index in 0..arch::word_to_usize(info.extra_caps()) {
                    let slot = if let Some(extra) = extra {
                        extra.slots[index]
                    } else {
                        cspace
                            .get_or_insert_with(|| {
                                CSpaceLookup::<C>::new((*sender).cap(TcbSlot::CSpace))
                            })
                            .find_slot((*source).cap(index).value())
                    };
                    if slot.is_null() {
                        break;
                    }
                    let cap = &(*slot).cap;
                    if !endpoint.is_null()
                        && let Some(cap) = EndpointCap::checked_from(cap)
                        && cap.endpoint::<C>() == endpoint
                    {
                        (*target).set_badge(index, Badge::from(cap.badge()));
                        unwrapped |= 1 << index;
                    } else {
                        if installed {
                            break;
                        }
                        let (root, index, depth) = (*target).receive_path();
                        let receiver_space =
                            CSpaceLookup::<C>::new((*receiver).cap(TcbSlot::CSpace));
                        let root_slot = receiver_space.find_slot(root.value());
                        if root_slot.is_null() {
                            break;
                        }
                        let Ok(dest) = resolve_slot_at_depth::<C>(
                            &(*root_slot).cap,
                            index,
                            depth,
                            true,
                            false,
                        ) else {
                            break;
                        };
                        if !(*dest).cap.is_empty() {
                            break;
                        }
                        let Ok(derived) = Self::derive_cap(slot, cap) else {
                            break;
                        };
                        Self::insert_cap(slot, dest, derived);
                        installed = true;
                        // The receive slot may also be in the sending side's CSpace. Subsequent
                        // paths must be looked up according to the new layout.
                        extra = None;
                    }
                    processed += 1;
                }
            }
            (*receiver).frame.user.x[0] = badge;
            (*receiver).frame.user.x[1] =
                MessageInfo::received(info.label(), unwrapped, processed, length).value();
        }
    }
}
