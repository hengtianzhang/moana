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
        /// `pub fn firmware_call(firmware: Cap<Firmware>, args: [u64; 8])
        /// -> (ErrorCode, [u64; 8]);`
        ///
        /// 请求为 `MessageInfo::new(1, 0, 0, 8)`。
        /// MR0–MR7 对应固件的 `x0`–`x7`，MR0 为功能号。
        /// 前四个 MR 在 syscall 的 `x2`–`x5`，其余在 IPC buffer 的 `msg[4..8]`。
        /// 使用 SMC 或 HVC 由平台决定，不由调用者在消息中选择。
        /// badge 为零允许该能力授权范围内的功能；badge 非零时，功能号必须等于 badge，
        /// 否则返回 `IllegalOperation`。只允许从零 badge 源能力 Mint 出限定功能号的副本。
        ///
        /// 请求不足八个 MR 返回 `TruncatedMessage`。
        /// 成功回复 `x0` 为零，label 为 [`ErrorCode::NoError`](crate::ErrorCode::NoError)，
        /// MR0–MR7 为固件返回的八个寄存器，不返回能力。
        /// 没有可写 IPC buffer 时只交付前四个 MR，实际数量以回复 `nr_mrs` 为准。
        /// 内核错误时 MR 改为错误详情；固件自身的错误码保留在结果中，不转成 ErrorCode。
        ///
        /// 固件可能阻塞、改变电源状态或不返回，执行时间不能由内核预算机制单独保证。
        /// 实时路径只能使用经过平台时延分析且已授权的固件功能。
        Call = 1,
    }
}
