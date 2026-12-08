// SPDX-License-Identifier: Apache-2.0
//! 消息字与附带能力传递，保持寄存器前缀和单接收槽语义。

use core::ptr;

use moa_uapi::{CAP_ADDRESS_BITS, CapRights, IpcBuffer, MessageInfo};

use super::{CapabilityKind, KernelState, ipc, resolve_slot_at_depth};
use crate::arch;
use crate::object::{Endpoint, Tcb, TcbSlot};

impl KernelState {
    /// 只覆盖接收方实际收到的寄存器消息字，保留剩余的寄存器现场。
    #[inline(always)]
    pub(crate) unsafe fn copy_message_registers(sender: *mut Tcb, receiver: *mut Tcb, length: u64) {
        // SAFETY: 发送方与接收方是不同线程，调用方将长度限制在零至四个字。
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

    #[inline(never)]
    pub(crate) unsafe fn transfer_buffered(
        sender: *mut Tcb,
        receiver: *mut Tcb,
        requested: u64,
    ) -> u64 {
        // SAFETY: 两个线程及其缓冲区在传递期间由本核保活。
        unsafe {
            let source = (*sender).ipc_buffer(false);
            let target = (*receiver).ipc_buffer(true);
            Self::copy_buffer_words(source, target, requested)
        }
    }

    /// 复制四个寄存器之后的消息字，返回含寄存器的实际交付长度。
    /// 两端的 IPC buffer 可以是同一物理页。
    #[inline]
    unsafe fn copy_buffer_words(
        source: *mut IpcBuffer,
        target: *mut IpcBuffer,
        requested: u64,
    ) -> u64 {
        let limit = if source.is_null() || target.is_null() { 4 } else { MessageInfo::MAX_MRS };
        let length = requested.min(limit);
        // SAFETY: 消息区已按能力验证，按字访问允许共享 Frame 及别名。
        unsafe {
            for index in 4..arch::word_to_usize(length) {
                let from = ptr::addr_of_mut!((*source).msg[index]);
                let to = ptr::addr_of_mut!((*target).msg[index]);
                ipc::store_word(to, ipc::load_word(from));
            }
        }
        length
    }

    pub(crate) unsafe fn deliver(
        sender: *mut Tcb,
        receiver: *mut Tcb,
        endpoint: *mut Endpoint,
        badge: u64,
        rights: CapRights,
    ) {
        // SAFETY: 发送方与接收方是有效线程，后备 Frame 能力由内核保活。
        unsafe {
            if let Some(label) = (*sender).fault.label {
                Self::deliver_fault(sender, receiver, badge, label);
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
            let source = (*sender).ipc_buffer(false);
            let target = (*receiver).ipc_buffer(true);
            let length = Self::copy_buffer_words(source, target, requested);
            let mut unwrapped = 0;
            let mut processed = 0;
            let mut installed = false;
            if !source.is_null() && !target.is_null() && rights.contains(CapRights::GRANT) {
                for index in 0..arch::word_to_usize(info.extra_caps()) {
                    let address = ipc::load_word(&raw mut (*source).caps_or_badges[index]);
                    let Ok(slot) = resolve_slot_at_depth(
                        (*sender).cap(TcbSlot::CSpace),
                        address,
                        CAP_ADDRESS_BITS,
                        false,
                        true,
                    ) else {
                        break;
                    };
                    let cap = &(*slot).cap;
                    if !endpoint.is_null()
                        && cap.is_kind(CapabilityKind::Endpoint)
                        && cap.pointer::<Endpoint>() == endpoint
                    {
                        ipc::store_word(&raw mut (*target).caps_or_badges[index], cap.data());
                        unwrapped |= 1 << index;
                    } else {
                        if installed {
                            break;
                        }
                        let root = ipc::load_word((&raw mut (*target).receive_cnode).cast());
                        let index = ipc::load_word(&raw mut (*target).receive_index);
                        let depth = ipc::load_word(&raw mut (*target).receive_depth);
                        let Ok(root_slot) = resolve_slot_at_depth(
                            (*receiver).cap(TcbSlot::CSpace),
                            root,
                            CAP_ADDRESS_BITS,
                            false,
                            false,
                        ) else {
                            break;
                        };
                        let Ok(dest) =
                            resolve_slot_at_depth(&(*root_slot).cap, index, depth, true, false)
                        else {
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
