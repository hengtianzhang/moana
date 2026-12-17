// SPDX-License-Identifier: Apache-2.0
//! 能力操作使用的 badge 与 `CNode` guard 编码。

use moa_types::newtype;

use crate::Badge;

newtype! {
    /// 能力附加数据，占一个 64 位消息字，由被操作能力的类型决定解释方式。
    ///
    /// Endpoint 和 Notification 使用完整的 badge 值，CNode 使用 guard 和 `guard_size`。
    /// 构造函数只编码字段，不校验对象类型、当前 badge 或 `CNode` 的槽数；
    /// 这些条件由相应的能力操作检查。`from` 保留完整整数。
    pub struct CapData(u64);
}

impl CapData {
    /// `CNode` 的 `guard_size` 字段位宽。
    pub const GUARD_SIZE_BITS: u32 = 6;
    /// guard 字段可编码的最大值。
    pub const MAX_GUARD: u64 = (1 << (u64::BITS - Self::GUARD_SIZE_BITS)) - 1;
    /// `guard_size` 字段可编码的最大值。
    pub const MAX_GUARD_SIZE: u64 = 63;

    /// 以完整的 64 位 badge 构造附加数据。
    #[inline(always)]
    pub const fn badge(badge: Badge) -> Self {
        Self::from(badge.value())
    }

    /// 编码 `CNode` guard，位 63–6 为 guard，位 5–0 为 `guard_size`。
    ///
    /// 各字段只保留自身位宽内的低位，不影响相邻字段，不做运行时断言。
    /// 内核安装 guard 时还会按 `guard_size` 截取 guard 的低位，
    /// 并要求 `guard_size` 与槽索引位数之和不超过 [`CAP_ADDRESS_BITS`](crate::CAP_ADDRESS_BITS)。
    #[inline]
    pub const fn cnode(guard: u64, guard_size: u64) -> Self {
        Self::from((guard << Self::GUARD_SIZE_BITS) | (guard_size & Self::MAX_GUARD_SIZE))
    }

    /// 按 `CNode` 格式读取编码中的 58 位 guard，不按 `guard_size` 再次裁减。
    #[inline(always)]
    pub const fn guard(self) -> u64 {
        self.value() >> Self::GUARD_SIZE_BITS
    }

    /// 按 `CNode` 格式读取 `guard_size`，范围为 0–63。
    #[inline(always)]
    pub const fn guard_size(self) -> u64 {
        self.value() & Self::MAX_GUARD_SIZE
    }
}
