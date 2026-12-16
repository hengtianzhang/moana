// SPDX-License-Identifier: Apache-2.0
//! 计算 IPC buffer 的内核地址并验证后备能力。

use core::ptr;

use moa_uapi::{CapRights, IpcBuffer, PhysAddr};

use crate::arch;
use crate::config::KernelConfig;
use crate::kernel::CapabilityKind;
use crate::object::{FrameCap, Tcb, TcbSlot};

impl FrameCap {
    /// 将 IPC buffer 的帧内偏移换算为内核线性地址。
    pub(crate) const fn ipc_buffer_at<C: KernelConfig>(&self, address: u64) -> *mut IpcBuffer {
        let offset = address & ((1 << self.size_bits()) - 1);
        arch::phys_to_virt_ptr::<C, _>(PhysAddr::from(self.physical() + offset))
    }
}

impl Tcb {
    #[inline(always)]
    pub(crate) fn ipc_buffer(&self, write: bool) -> *mut IpcBuffer {
        let required =
            if write { CapRights::READ.union(CapRights::WRITE) } else { CapRights::READ };
        if self.cap(TcbSlot::IpcBuffer).permits(CapabilityKind::Frame, required) {
            arch::speculation_barrier();
            self.ipcbuf
        } else {
            ptr::null_mut()
        }
    }
}
