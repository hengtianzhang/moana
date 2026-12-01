// SPDX-License-Identifier: Apache-2.0
//! 本核的虚拟内存故障处理。

use crate::halt;

/// 触发虚拟内存故障的访问类型。
pub(crate) enum VmFaultType {
    Data,
    Instruction,
}

/// VM fault 快速路径的占位实现。
#[inline(always)]
pub(crate) fn fastpath_vm_fault(_fault_type: VmFaultType) -> ! {
    halt::halt()
}
