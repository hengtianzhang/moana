// SPDX-License-Identifier: Apache-2.0
//! 本核线程调度。

/// 选择本核下一运行线程的占位实现。
#[inline(always)]
pub(crate) const fn schedule() {}

/// 按已选线程的状态准备其恢复执行的占位实现。
#[inline(always)]
pub(crate) const fn activate_thread() {}
