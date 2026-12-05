// SPDX-License-Identifier: Apache-2.0
//! 调度预算的配置。

use moa_bitflags::bitflags;
use moa_types::repr_enum;

bitflags! {
    /// 调度上下文配置标志，未知位由内核忽略。
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
    pub struct SchedContextFlags: u64 {
        /// 使用 sporadic server 的补充规则；否则使用默认的非 sporadic 规则。
        const SPORADIC = 1;
    }
}

repr_enum! {
    /// [`SchedControl`](crate::SchedControl) 能力接受的方法编号。
    ///
    /// 该控制能力决定可配置的处理器，不通过参数选择其他核。
    /// 通过 [`Syscall::Call`](crate::Syscall::Call) 调用，目标能力位于 `x0`。
    /// 原型描述语义参数。回复 label 为 [`ErrorCode`](crate::ErrorCode)，
    /// 成功时 `x0` 为零，回复不含 MR 或能力。
    /// 未知 label 返回 `IllegalOperation`，参数不足返回 `TruncatedMessage`。
    pub enum SchedControlOp: u64 {
        /// 配置调度上下文的预算、周期、补充项容量和超时标识。
        ///
        /// ```text
        /// pub fn sched_control_configure(ctl: Cap<SchedControl>, sc: Cap<SchedContext>,
        ///     budget: moa_time::TimeNs, period: moa_time::TimeNs, extra_refills: u64, badge: Badge,
        ///     flags: SchedContextFlags) -> ErrorCode;
        /// ```
        ///
        /// 请求为 `MessageInfo::with_caps(1, 1, 5)`。
        /// MR0–MR4 依次为 `budget`、`period`、`extra_refills`、`badge`、`flags`；
        /// 附带能力 0 为 `sc`。MR4 位于调用线程 IPC buffer 的 `msg[4]`。
        /// `budget`、`period` 均以纳秒计，要求 `0 < budget <= period`。
        /// 内核把预算向下、周期向上换算为 tick，避免换算提高申请的时间占比；
        /// 换算后仍须满足平台的最小预算与可表示范围。
        /// 相等的预算和周期表示轮转时间片，使用向下换算后的预算，不施加周期限流。
        /// `extra_refills` 是两个基础补充项之外的数量，上限为创建时分配的记录总数减二。
        /// badge 用于标识超时故障中的调度上下文，不修改任何能力的 badge。
        ///
        /// 新建或非活动 SC 建立初始预算；正在使用的 SC 保留必要的带宽约束，
        /// 重配置不保证立即获得一份全新的预算。此操作不代替 Bind 或 TCB Resume。
        /// 附带能力不是 SC 返回 `InvalidCapability`；时间或补充项数量越界返回 `RangeError`。
        /// 时间相关的错误上下界同样以纳秒返回，不能暴露内部 tick 单位。
        /// 调整补充队列和重新调度的耗时与现有状态有关。
        Configure = 1,
    }
}
