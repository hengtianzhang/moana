// SPDX-License-Identifier: Apache-2.0
//! ABI 时间单位。

use moa_types::newtype;

newtype! {
    /// 以纳秒为单位的时间长度，占一个 64 位消息字。
    ///
    /// 调度预算、周期、已消耗时间和调度域时长统一使用此单位。
    /// 构造时保留完整数值，范围和最小可用时长由内核在相应方法中检查。
    /// 纳秒是接口单位，实际计时与调度精度仍受硬件计时器频率限制。
    /// 内核负责与计时器 tick 转换；用户态不得把 tick 或微秒直接传入。
    pub struct TimeNs(u64);
}
