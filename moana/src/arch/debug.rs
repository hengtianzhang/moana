// SPDX-License-Identifier: Apache-2.0

use crate::kernel::Tcb;

/// 恢复选中线程的硬件断点、观察点及单步状态的占位实现。
#[inline(always)]
pub(super) const fn restore_user_dbg_context(_tcb: *mut Tcb) {}
