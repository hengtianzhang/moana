// SPDX-License-Identifier: Apache-2.0
//! 内核对象调用的回复结果。

use moa_types::repr_enum;

/// 能力查找失败的具体原因。
///
/// 在 `FailedLookup` 回复中，源／目标标记之后依次传输原因编号和详情。
/// 故障消息使用同一组编号和详情，位数按完整的 64 位消息字传输。
///
/// | 种类 | 编号 | 消息字数 | 详情 |
/// | --- | ---: | ---: | --- |
/// | `InvalidRoot` | 1 | 1 | — |
/// | `MissingCapability` | 2 | 2 | 剩余位数 |
/// | `DepthMismatch` | 3 | 3 | 剩余位数、当前层需要的位数 |
/// | `GuardMismatch` | 4 | 4 | 剩余位数、guard 值、guard 位数 |
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LookupError {
    /// 查找根不是有效的 `CNode`。
    InvalidRoot,
    /// 查找路径中的能力缺失。
    MissingCapability {
        /// 尚未解析的位数。
        bits_left: u8,
    },
    /// 当前层需要的位数与指定的查找深度不匹配。
    DepthMismatch {
        /// 尚未解析的位数。
        bits_left: u8,
        /// 当前层需要的位数。提前遇到非 `CNode` 时为零。
        required_bits: u8,
    },
    /// 地址中的 guard 与能力的 guard 不匹配。
    GuardMismatch {
        /// 尚未解析的位数。
        bits_left: u8,
        /// 能力中的 guard 位数。
        guard_bits: u8,
        /// 能力中的 guard 值。
        guard: u64,
    },
}

repr_enum! {
    /// 内核对象回复的 [`MessageInfo::label`](crate::MessageInfo::label) 值。
    ///
    /// 成功回复的 MR 布局由对象方法定义，错误详情的布局见各变体。
    /// 只读取回复消息头 `nr_mrs` 指定的有效消息字。
    pub enum ErrorCode: u64, start = 0, step = 1 {
        /// 操作成功。
        NoError,
        /// 参数无效，MR0 为参数序号。
        InvalidArgument,
        /// 能力不适用于该操作，MR0 为能力参数序号。
        InvalidCapability,
        /// 对象不支持该操作，或当前状态不允许执行。
        IllegalOperation,
        /// 参数超出允许范围，MR0 和 MR1 分别为允许的下限和上限。
        RangeError,
        /// 地址或范围未满足对齐要求。
        AlignmentError,
        /// 对象方法内部的能力查找失败。
        ///
        /// MR0 为 1 表示查找源，0 表示查找目标；MR1 起按 [`LookupError`] 编码。
        /// 调用目标或附带能力地址在进入对象方法前查找失败时，
        /// 按系统调用的故障规则处理，不产生本错误回复。
        FailedLookup,
        /// 请求缺少该方法需要的消息字或附带能力。
        TruncatedMessage,
        /// 目标位置已有对象或能力，须先删除。
        DeleteFirst,
        /// 仍有派生能力，须先撤销。
        RevokeFirst,
        /// 可用内存不足，MR0 为剩余字节数。
        NotEnoughMemory,
        /// 资源当前状态不允许执行该操作，状态改变后可重试。
        ResourceBusy,
    }
}
