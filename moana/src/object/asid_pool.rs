// SPDX-License-Identifier: Apache-2.0
//! ASID 池及其登记项。

use core::{ptr, slice};

use moa_sizes::Sizes;

#[derive(Debug)]
#[repr(C, align(4096))]
pub(crate) struct AsidPool {
    pub(crate) roots: [*mut u64; 512],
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

const _: () = assert!(size_of::<AsidPool>() == usize::SZ_4K);
