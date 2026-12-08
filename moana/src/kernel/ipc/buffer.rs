// SPDX-License-Identifier: Apache-2.0
//! 验证 IPC buffer 的后备能力，访问寄存器消息字和共享内存。

use core::ptr;

use moa_uapi::{CapRights, IpcBuffer, MessageInfo, PhysAddr};

use crate::arch;
use crate::kernel::CapabilityKind;
use crate::object::{FrameCap, Tcb, TcbSlot};

impl Tcb {
    pub(crate) unsafe fn message_word(&self, index: usize) -> u64 {
        // SAFETY: 调用方保证有效线程；index 在消息头限制的有效前缀内。
        unsafe {
            let registers = &self.frame.user;
            match index {
                0 => registers.x[2],
                1 => registers.x[3],
                2 => registers.x[4],
                3 => registers.x[5],
                _ => {
                    let buffer = self.ipc_buffer(false);
                    (*buffer).mr(index)
                },
            }
        }
    }

    pub(crate) unsafe fn write_message_word(&mut self, index: usize, word: u64) {
        // SAFETY: 调用方保证有效线程；内存部分只在有效且可写的 IPC buffer 上调用。
        unsafe {
            match index {
                0 => self.frame.user.x[2] = word,
                1 => self.frame.user.x[3] = word,
                2 => self.frame.user.x[4] = word,
                3 => self.frame.user.x[5] = word,
                _ => {
                    let buffer = self.ipc_buffer(true);
                    (*buffer).set_mr(index, word);
                },
            }
        }
    }

    pub(crate) fn message_length(&self) -> usize {
        let length = arch::word_to_usize(MessageInfo::from(self.frame.user.x[1]).nr_mrs());
        if length <= 4 {
            return length;
        }
        let max = if self.ipc_buffer(false).is_null() {
            4
        } else {
            arch::word_to_usize(MessageInfo::MAX_MRS)
        };
        length.min(max)
    }

    /// 安装或清空内部 Frame 槽后，记录 IPC buffer 在内核线性映射中的位置。
    pub(crate) const fn set_buffer_address(&mut self, user_address: u64) {
        self.ipcbuf = if user_address != 0
            && let Some(cap) = FrameCap::checked_from(self.cap(TcbSlot::IpcBuffer))
        {
            let offset = user_address & ((1 << cap.size_bits()) - 1);
            arch::phys_to_virt_ptr(PhysAddr::from(cap.physical() + offset))
        } else {
            ptr::null_mut()
        };
    }

    pub(crate) const fn ipc_buffer(&self, write: bool) -> *mut IpcBuffer {
        let required =
            if write { CapRights::READ.union(CapRights::WRITE) } else { CapRights::READ };
        if self.cap(TcbSlot::IpcBuffer).permits(CapabilityKind::Frame, required) {
            self.ipcbuf
        } else {
            ptr::null_mut()
        }
    }
}
