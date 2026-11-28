// SPDX-License-Identifier: Apache-2.0
//! 内核对象调用的回复结果。

use moa_types::repr_enum;

repr_enum! {
    /// [`ErrorCode::FailedLookup`] 的 MR1，编号沿用 seL4。
    ///
    /// MR0 为源／目标标记；下表的字数包含 MR0 和 MR1。
    /// 所有位数均在 0–64 之间，仍按完整的 64 位消息字传输。
    ///
    /// | 种类 | 总字数 | MR2 | MR3 | MR4 |
    /// | --- | ---: | --- | --- | --- |
    /// | `InvalidRoot` | 2 | — | — | — |
    /// | `MissingCapability` | 3 | 剩余位数 | — | — |
    /// | `DepthMismatch` | 4 | 剩余位数 | 当前层的位数 | — |
    /// | `GuardMismatch` | 5 | 剩余位数 | 能力的 guard 值 | guard 位数 |
    ///
    /// MR4 通过 IPC buffer 交付；没有可写缓冲区时，回复可能不足完整的五个字。
    pub enum LookupFailure: u64, start = 1, step = 1 {
        /// 查找根不是有效的 `CNode`。
        InvalidRoot,
        /// 查找路径中的能力缺失。
        MissingCapability,
        /// 当前层需要的位数与指定的查找深度不匹配。
        DepthMismatch,
        /// 地址中的 guard 与能力的 guard 不匹配。
        GuardMismatch,
    }
}

repr_enum! {
    /// 内核对象回复的 [`MessageInfo::label`](crate::MessageInfo::label) 值。
    ///
    /// 编号沿用 seL4。零表示成功，其他值表示对象操作错误；
    /// IPC 系统调用本身不额外返回这个枚举，用户消息的 label 也不受本枚举约束。
    /// 对象方法声明的语义原型以 `ErrorCode` 表示回复结果，实际仍通过消息头传递。
    ///
    /// 错误详情位于回复 MR 中，只能读取回复消息头的 `nr_mrs` 覆盖的部分。
    /// 没有错误详情的变体产生零个 MR；成功回复的 MR 由具体对象方法定义。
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
        /// MR0 为 1 表示查找源，0 表示查找目标；MR1 起按 [`LookupFailure`] 编码。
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
    }
}
