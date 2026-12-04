// SPDX-License-Identifier: Apache-2.0
//! 调度上下文的绑定与用量读取。

use moa_types::repr_enum;

repr_enum! {
    /// [`SchedContext`](crate::SchedContext) 能力接受的方法编号。
    ///
    /// 通过 [`Syscall::Call`](crate::Syscall::Call) 调用，目标能力位于 `x0`。
    /// 原型描述语义参数。回复 label 为 [`ErrorCode`](crate::ErrorCode)，`x0` 为零；
    /// 成功回复除明确列出的 MR 外不含其他数据，也不返回能力。
    /// 失败时结果值无效，MR 改为错误详情。未知 label 返回 `IllegalOperation`，
    /// 缺少附带能力返回 `TruncatedMessage`，附带对象类型错误返回 `InvalidCapability`。
    /// SC 可同时关联一个 TCB 和一个 Notification，两种绑定关系相互独立。
    pub enum SchedContextOp: u64, start = 1, step = 1 {
        /// 绑定到线程或通知对象。
        ///
        /// ```text
        /// pub fn sched_context_bind(sc: Cap<SchedContext>, obj: Cap<SchedBindable>) -> ErrorCode;
        /// ```
        ///
        /// 请求为 `MessageInfo::new(1, 0, 1, 0)`，附带能力 0 为 `obj`。
        /// 对 TCB 绑定时，双方不能已有 TCB–SC 绑定；
        /// 对 Notification 绑定时，双方不能已有 Notification–SC 绑定。
        /// 重复绑定到同一对象也返回 `IllegalOperation`。
        /// 目标线程已阻塞而 SC 当前没有足够的可用预算时，同样返回 `IllegalOperation`。
        /// 绑定 SC 不清除 TCB 的显式挂起状态，也不自动完成尚未满足的 IPC 等待。
        /// Notification 可在唤醒无 SC 的线程时借出自己的 SC。
        Bind,
        /// 解除 SC 的线程、通知对象及回复链关联。
        ///
        /// `pub fn sched_context_unbind(sc: Cap<SchedContext>) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(2, 0, 0, 0)`。
        /// 未绑定时成功；SC 当前属于调用线程时返回 `IllegalOperation`。
        /// 被解除的线程不再拥有该预算，不删除 TCB、Notification 或 Reply 对象。
        Unbind,
        /// 只解除与指定对象的绑定。
        ///
        /// ```text
        /// pub fn sched_context_unbind_object(sc: Cap<SchedContext>,
        ///     obj: Cap<SchedBindable>) -> ErrorCode;
        /// ```
        ///
        /// 请求为 `MessageInfo::new(3, 0, 1, 0)`，附带能力 0 为 `obj`。
        /// 指定对象必须实际绑定到此 SC，其他种类的绑定保持不变。
        /// 对象未绑定到此 SC，或指定 TCB 就是调用线程时，返回 `IllegalOperation`。
        UnbindObject,
        /// 读取并扣除累计消耗的处理器时间。
        ///
        /// `pub fn sched_context_consumed(sc: Cap<SchedContext>) -> (ErrorCode, moa_time::TimeNs);`
        ///
        /// 请求为 `MessageInfo::new(4, 0, 0, 0)`，成功回复 MR0 为 `consumed`，以纳秒计。
        /// 统计针对 SC，包含借用它运行的线程，不表示墙钟经过的时间或剩余预算。
        /// 内核结算当前已记账的用量，把 tick 向下换算为纳秒，并扣除已读取的计数。
        /// 用量超出单个返回值可表示的范围时，返回可表示的一段，保留其余用量供后续读取。
        /// 不充值预算，也不清除补充队列。
        Consumed,
        /// 请求调度 SC 当前关联的线程，并读取该 SC 的累计消耗。
        ///
        /// `pub fn sched_context_yield_to(sc: Cap<SchedContext>) -> (ErrorCode, moa_time::TimeNs);`
        ///
        /// 请求为 `MessageInfo::new(5, 0, 0, 0)`，成功回复 MR0 为纳秒单位的 `consumed`。
        /// SC 必须关联其他线程，且该线程的优先级不超过调用者的 MCP，
        /// 否则返回 `IllegalOperation`。
        /// 目标可运行、有可用预算且优先级不低于调用者时，安排目标先运行；
        /// 否则可能立即返回，不保证目标执行过，也不替目标提供预算。
        /// 调用者重新获得调度时才取得延迟回复，等待时间没有固定上限。
        /// 用量读取和扣除规则同 [`Consumed`](Self::Consumed)，
        /// 返回值可能包含此前未读取的用量，不只是这一次让出期间的增量。
        YieldTo,
    }
}
