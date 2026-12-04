// SPDX-License-Identifier: Apache-2.0
//! 调度域及其循环调度表。

use moa_types::repr_enum;

repr_enum! {
    /// [`DomainControl`](crate::DomainControl) 能力接受的方法编号。
    ///
    /// 通过 [`Syscall::Call`](crate::Syscall::Call) 调用，目标能力位于 `x0`。
    /// 原型描述语义参数。回复 label 为 [`ErrorCode`](crate::ErrorCode)，
    /// 成功时 `x0` 为零，回复不含 MR 或能力。
    /// 域数由本核启动配置指定，见 [`RootBootInfo::domain_count`](crate::RootBootInfo::domain_count)。
    /// 域只在自己的时间窗口内参与调度。
    /// 未知 label 返回 `IllegalOperation`，参数不足返回 `TruncatedMessage`。
    pub enum DomainControlOp: u64, start = 1, step = 1 {
        /// 将线程移入指定调度域。
        ///
        /// `pub fn domain_set(ctl: Cap<DomainControl>, tcb: Cap<Tcb>, domain: u64) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::with_caps(1, 1, 1)`，MR0 为 `domain`，附带能力 0 为 `tcb`。
        /// 域编号使用完整消息字检查，必须小于配置的域数。
        /// 编号越界或附带能力不是 TCB 返回 `InvalidArgument`。
        /// 重新安排就绪队列；若移出当前域，线程要等待新域的时间窗口。
        Set,
        /// 修改循环调度表的一项。
        ///
        /// ```text
        /// pub fn domain_schedule_configure(ctl: Cap<DomainControl>, index: u64, domain: u64,
        ///     duration: moa_time::TimeNs) -> ErrorCode;
        /// ```
        ///
        /// 请求为 `MessageInfo::new(2, 3)`，MR0–MR2 为 `index`、`domain`、`duration`。
        /// `index` 是调度表下标，不是能力槽地址；最后一项保留为结束标记，不可修改。
        /// `duration` 以纳秒计，非零时向上换算为 tick，实际窗口不会短于请求值。
        /// 换算溢出或超过内部时长范围返回 `InvalidArgument`。
        /// `(domain, duration) = (0, 0)` 表示结束标记；时长为零而域非零也返回该错误。
        /// 当前起始项不能改成结束标记。下标或域越界返回 `RangeError`。
        /// 修改用于之后读取该项，不立即重置当前窗口的剩余时间。
        ScheduleConfigure,
        /// 选择起始项并立即结束当前域窗口。
        ///
        /// `pub fn domain_schedule_set_start(ctl: Cap<DomainControl>, index: u64) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(3, 1)`，MR0 为调度表下标 `index`。
        /// 下标越界返回 `RangeError`，目标为结束标记返回 `InvalidArgument`。
        /// 成功后立即请求重新调度，从新起始项运行；遇结束标记再回到此项循环。
        /// 调用线程可能随域切换失去运行资格，恢复时间取决于域表与预算。
        ScheduleSetStart,
    }
}
