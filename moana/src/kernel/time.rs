// SPDX-License-Identifier: Apache-2.0
//! 本核调度时间记账。

/// 更新本核调度时间戳的占位实现。
#[inline(always)]
pub(crate) const fn update_timestamp() {}

/// 检查当前调度上下文的预算是否充足，占位实现始终返回 `true`。
#[inline(always)]
pub(crate) const fn check_budget() -> bool {
    true
}
