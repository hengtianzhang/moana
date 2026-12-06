// SPDX-License-Identifier: Apache-2.0
//! 线程浮点和 SIMD 上下文的操作。

use moa_types::repr_enum;

repr_enum! {
    /// [`FpContext`](crate::FpContext) 的方法。新建对象的寄存器全部为零。
    /// 删除最后一份上下文能力或销毁目标 TCB 时自动解除绑定。
    pub enum FpContextOp: u64, start = 1, step = 1 {
        /// `pub fn fp_context_bind(fp: Cap<FpContext>, tcb: Cap<Tcb>) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::with_caps(1, 1, 0)`，附带能力 0 为目标 TCB。
        /// 任一方已有绑定时返回 `IllegalOperation`。
        /// 绑定后，线程执行 FP 或 SIMD 指令时使用此对象的寄存器现场。
        Bind,
        /// `pub fn fp_context_unbind(fp: Cap<FpContext>) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(2, 0)`。保留寄存器现场供下次绑定使用。
        /// 未绑定时返回 `IllegalOperation`。
        /// 解绑后线程执行 FP 或 SIMD 指令会触发 `UserException`。
        Unbind,
        /// ```text
        /// pub fn fp_context_read_registers(fp: Cap<FpContext>, start: u64, count: u64)
        ///     -> (ErrorCode, u64);
        /// ```
        ///
        /// 两个请求字 MR0、MR1 依次为 `start` 和 `count`。
        /// 范围须非空，且在 [`UserFpContext`](crate::UserFpContext) 的有效字数内。
        /// 内核把选定的现场字写入调用线程 IPC buffer 的 `msg[start..start + count]`。
        /// 缺少可写缓冲区返回 `TruncatedMessage`。成功回复不含消息字，标准库返回 `count`。
        ReadRegisters,
        /// ```text
        /// pub fn fp_context_write_registers(fp: Cap<FpContext>, start: u64, count: u64) -> ErrorCode;
        /// ```
        ///
        /// 两个请求字 MR0、MR1 依次为 `start` 和 `count`。
        /// 内核从调用线程 IPC buffer 的 `msg[start..start + count]` 读取同下标的现场字。
        /// 范围须非空且在 [`UserFpContext`](crate::UserFpContext) 内。
        /// 缺少可读缓冲区返回 `TruncatedMessage`。成功回复不含消息字。
        /// 已绑定时，写入会更新目标线程的 FP/SIMD 现场。
        WriteRegisters,
    }
}
