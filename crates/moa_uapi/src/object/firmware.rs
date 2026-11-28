// SPDX-License-Identifier: Apache-2.0
//! 固件调用。

use moa_types::repr_enum;

repr_enum! {
    /// [`Firmware`](crate::Firmware) 能力接受的方法编号。
    ///
    /// 通过 [`Syscall::Call`](crate::Syscall::Call) 调用，目标能力位于 `x0`。
    /// 原型描述语义参数；本 crate 不执行固件调用。
    /// 发送调用也能触发固件操作，但不能取得返回结果。
    /// 未知 label 或不支持固件调用的平台返回 `IllegalOperation`。
    pub enum FirmwareOp: u64 {
        /// 通过平台选择的 SMCCC 通道调用固件。
        ///
        /// `pub fn firmware_call(firmware: Cap<Firmware>, args: &mut [u64; 8]) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(1, 0, 0, 8)`。
        /// 请求按 `x0` 到 `x7` 依次编码为 MR0–MR7。
        /// MR0–MR3 位于 syscall 寄存器，MR4–MR7 位于 IPC buffer 的 `msg[4..8]`。
        /// 内核使用请求的前八个字，少于八个有效字时返回 `TruncatedMessage`。
        /// 使用 SMC 或 HVC 由平台决定，不由调用者在消息中选择。
        /// badge 为零允许该能力授权范围内的功能。badge 非零时，
        /// 按平台调用约定识别的功能号必须等于 badge，否则返回 `IllegalOperation`。
        /// 只允许从零 badge 源能力 Mint 出限定功能号的副本。
        ///
        /// 成功回复的 syscall `x0` 为零，label 为
        /// [`ErrorCode::NoError`](crate::ErrorCode::NoError)。
        /// MR0–MR7 为固件返回后的寄存器值，使用与请求相同的传输位置。
        /// 没有可写 IPC buffer 时只交付前四个 MR，实际字数以回复的 `nr_mrs` 为准。
        /// 回复的 `extra_caps` 和 `caps_unwrapped` 均为零。
        /// 内核错误按通用对象调用约定报告，固件自身的错误码保存在回复的 MR0。
        ///
        /// 固件可能阻塞、改变电源状态或不返回，执行时间不能由内核预算机制单独保证。
        /// 实时路径只能使用经过平台时延分析且已授权的固件功能。
        Call = 1,
    }
}

impl FirmwareOp {
    /// 完整固件请求和回复各使用的寄存器字数。
    pub const WORDS: usize = 8;
}
