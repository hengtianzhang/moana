// SPDX-License-Identifier: Apache-2.0
//! 每核地址空间状态与 ASID 根表查询。

use crate::kernel::KernelState;
use crate::object::AsidTable;
use crate::syscall::{Result, failed_lookup};

/// 本核的用户地址空间登记表和空映射。
#[derive(Debug)]
#[repr(C)]
pub(crate) struct VmState {
    pub(crate) asids: AsidTable,
    pub(crate) empty_mmu: u64,
}

impl VmState {
    pub(crate) const fn new() -> Self {
        Self { asids: AsidTable::new(), empty_mmu: 0 }
    }
}

impl KernelState {
    #[inline(always)]
    pub(crate) fn root_for_asid(&self, asid: u16) -> Result<*mut u64> {
        let root = self.vm.asids.lookup_root(asid);
        if root.is_null() { Err(failed_lookup(0)) } else { Ok(root) }
    }
}
