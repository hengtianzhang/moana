// SPDX-License-Identifier: Apache-2.0
//! 页表、ASID 池及 IRQ 的固定大小状态。

use core::{ptr, slice};

use moa_sizes::Sizes;

use super::CapabilitySlot;

#[derive(Debug)]
#[repr(C, align(4096))]
pub(crate) struct AsidPool {
    pub(crate) roots: [*mut u64; 512],
}

#[cfg(test)]
impl AsidPool {
    pub(crate) const EMPTY: Self = Self { roots: [ptr::null_mut(); 512] };
}

/// 已登记的 ASID 池。只有前 initialized 个根槽可以读取。
#[derive(Clone, Copy, Debug)]
pub(crate) struct AsidPoolEntry {
    pub(crate) pool: *mut AsidPool,
    pub(crate) initialized: usize,
}

impl AsidPoolEntry {
    pub(crate) const EMPTY: Self = Self { pool: ptr::null_mut(), initialized: 0 };

    /// 先复用已释放的 ASID，再扩展已初始化的前缀。
    pub(super) unsafe fn assign(
        &mut self,
        first: usize,
        end: usize,
        root: *mut u64,
    ) -> Option<usize> {
        // SAFETY: 调用者已验证池的身份，end 不超过其容量。未发布的槽只写不读。
        unsafe {
            let roots = self.pool.cast::<*mut u64>();
            let used = slice::from_raw_parts(roots, self.initialized.min(end));
            if let Some(index) = used.get(first..)?.iter().position(|entry| entry.is_null()) {
                let index = first + index;
                roots.add(index).write(root);
                return Some(index);
            }
            if self.initialized >= end {
                return None;
            }
            let index = self.initialized;
            roots.add(index).write(root);
            self.initialized += 1;
            Some(index)
        }
    }
}

#[derive(Debug)]
pub(crate) struct IrqState {
    pub(crate) claimed: bool,
    pub(crate) reserved: bool,
    /// 自上次交付以来，handler 已经请求 GIC 使能此中断。
    pub(crate) enabled_by_ack: bool,
    pub(crate) notification: CapabilitySlot,
}

const _: () = assert!(size_of::<AsidPool>() == usize::SZ_4K);
