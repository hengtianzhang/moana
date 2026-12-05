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
        /// pub fn fp_context_read_registers(fp: Cap<FpContext>, start: u64, count: u64) -> ErrorCode;
        /// ```
        ///
        /// MR0 为起始字下标，MR1 为字数。范围须非空且在
        /// [`UserFpContext`](crate::UserFpContext) 内。回复从 MR0 起写入实际读取的字。
        /// IPC buffer 无内核写权限或不存在时，最多返回四个字。
        ReadRegisters,
        /// ```text
        /// pub fn fp_context_write_registers(fp: Cap<FpContext>, start: u64, count: u64) -> ErrorCode;
        /// ```
        ///
        /// MR0 为起始字下标，MR1 为字数，MR2 起为待写入的字。
        /// 范围须非空且在 [`UserFpContext`](crate::UserFpContext) 内。
        /// 已绑定时，写入会更新目标线程的 FP/SIMD 现场。
        WriteRegisters,
    }
}
