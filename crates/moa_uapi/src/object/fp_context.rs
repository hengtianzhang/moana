// SPDX-License-Identifier: Apache-2.0
//! 线程浮点和 SIMD 上下文的绑定方法。

use moa_types::repr_enum;

repr_enum! {
    /// [`FpContext`](crate::FpContext) 的方法。新建对象的寄存器全部为零。
    /// 删除最后一份上下文能力或销毁目标 TCB 时自动解除绑定。
    pub enum FpContextOp: u64, start = 1, step = 1 {
        /// `pub fn fp_context_bind(fp: Cap<FpContext>, tcb: Cap<Tcb>) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(1, 0, 1, 0)`，附带能力 0 为目标 TCB。
        /// 任一方已有绑定时返回 `IllegalOperation`。
        /// 绑定后，线程执行 FP 或 SIMD 指令时使用此对象的寄存器现场。
        Bind,
        /// `pub fn fp_context_unbind(fp: Cap<FpContext>) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(2, 0, 0, 0)`。保留寄存器现场供下次绑定使用。
        /// 未绑定时返回 `IllegalOperation`。
        /// 解绑后线程执行 FP 或 SIMD 指令会触发 `UserException`。
        Unbind,
    }
}
