// SPDX-License-Identifier: Apache-2.0
//! 系统调用编号及用户可见契约。

use moa_types::repr_enum;

repr_enum! {
    /// 系统调用编号、寄存器约定和用户可见契约。
    ///
    /// 下文规定用户态可以依赖的行为。通用约定适用于所有调用，
    /// 各调用只说明特有语义和例外。
    ///
    /// # 调用模型
    ///
    /// 系统调用采用 seL4 MCS 的对象调用模型。目标为 endpoint、notification 或 reply 时，
    /// 执行对应的 IPC 操作；目标为内核对象时，由能力的对象类型和消息头的 `label` 选择方法。
    /// 内核对象方法使用 [`Call`](Syscall::Call) 获得回复，
    /// 也可通过 [`Send`](Syscall::Send) 或 [`TrySend`](Syscall::TrySend) 发起单向调用。
    /// 对象方法不单独占用 syscall 编号。
    ///
    /// `signal`、`wait`、`try_wait`、`reply` 和 `ipi_signal` 是用户态封装，
    /// 它们分别对 notification、reply 或 IPI 发送能力使用已有的发送、接收调用。
    ///
    /// # 寄存器
    ///
    /// 当前目标为 `AArch64`：调用桩执行 `svc #0`，`x8` 传递完整的 64 位调用编号。
    /// 输入的能力地址、消息头和 MR 各占一个寄存器。发送时 `dest` 位于 `x0`，
    /// 接收或组合调用的 `src` 位于 `x0`；`info` 位于 `x1`，MR0–MR3 位于 `x2`–`x5`。
    /// 带回复对象的调用固定用 `x6` 传递 `reply`。
    /// 两种发送与接收的组合调用另用 `x7` 传递 `dest`：
    /// [`TrySendRecvCall`](Syscall::TrySendRecvCall) 与 [`TrySendRecv`](Syscall::TrySendRecv)。
    ///
    /// 接收结果为 `(badge, info, mr0, mr1, mr2, mr3)`，依次位于 `x0`–`x5`。
    /// 没有结果的调用不改写参数寄存器。其余寄存器在调用前后保持不变，
    /// 包括未声明为结果的参数寄存器、`x6`–`x30`、`SP` 和 FP/SIMD 寄存器。
    /// TLS 固定使用 `TPIDR_EL0`，随线程上下文保存和恢复。
    /// `TPIDRRO_EL0` 保存本线程的自定义值，EL0 可直接读取。
    ///
    /// 各枚举项中的函数原型以语义类型说明参数和结果，不表示本 crate 提供这些函数，
    /// 也不要求用户态调用桩采用相同的 Rust 接口；实际寄存器分配遵循上述约定。
    /// [`Cap<T>`](crate::Cap) 表示能力地址，类型参数标明期望的对象类型：
    /// [`AnyObject`](crate::AnyObject) 是任意对象，
    /// [`Waitable`](crate::Waitable) 是 endpoint 或 notification，
    /// [`Reply`](crate::Reply) 是回复对象。实际对象类型和权限仍由内核检查。
    /// [`Badge`](crate::Badge) 是收到的对端标识或通知位集合，
    /// [`MessageInfo`](crate::MessageInfo) 是一个字的消息头，
    /// MR 中的消息数据保留 `u64` 表示。
    ///
    /// # 消息
    ///
    /// `MessageInfo` 从高位到低位依次为 `label`、`caps_unwrapped`、`extra_caps`、`nr_mrs`，
    /// 分别占 52、3、2、7 位。`nr_mrs` 指定有效 MR 总数，最多为 122，
    /// 已包含走寄存器的 MR0–MR3。MR4–MR121 位于当前线程 [`IpcBuffer`](crate::IpcBuffer)，
    /// 对应 `msg[4..122]`，最多 118 个消息字通过内存传输。
    /// 内核 IPC 传输不读写 `msg[0..4]`；这四槽可供用户态封装暂存寄存器消息字，
    /// 由调用桩负责与 `x2`–`x5` 之间的搬运，不属于内核自动同步的内容。
    /// `extra_caps` 指定最多三个附带能力地址，位于 `caps_or_badges[0..extra_caps]`。
    /// `label` 在用户消息中由应用定义，在内核对象调用中选择方法，在内核对象回复中表示操作结果。
    /// 收到消息后，`info.nr_mrs()` 表示实际交付的 MR 数量；
    /// 只有该数量覆盖的 MR 有效，不能把其余寄存器或缓冲区槽位解释为本次消息。
    ///
    /// 收到 notification 时只写 `x0`，其值为累积的 badge 位集合；
    /// 非阻塞接收没有收到任何消息或信号时也只写 `x0`，值为零。
    /// 这两种情况下 `x1`–`x5` 保持调用前的值，不能把其中的旧内容解释为新消息。
    /// 应用通过 badge 取值约定区分消息与通知，零 badge 也不能普遍表示接收失败。
    ///
    /// # 错误
    ///
    /// IPC 调用没有统一的整数错误返回值。能力路径查找失败时，
    /// 阻塞发送和接收转为能力故障，非阻塞发送静默作废。
    /// 接收的能力类型或权限无效时也转为能力故障，包括非阻塞接收。
    /// 发送的能力槽为空、类型或权限无效时属于操作错误：
    /// [`Call`](Syscall::Call) 可收到错误回复，发送调用没有回复通道，错误被丢弃。
    /// 内核对象方法通过回复消息的 `label` 返回 [`ErrorCode`](crate::ErrorCode)，
    /// MR 携带错误详情。
    ///
    /// # 阻塞与调度
    ///
    /// 非阻塞消息操作不等待交付条件成立，包括 [`TrySend`](Syscall::TrySend)、
    /// [`TryRecv`](Syscall::TryRecv) 和 [`TryRecvCall`](Syscall::TryRecvCall)。
    /// 非阻塞接收仍可能进入故障处理，名称不承诺固定的完成时间。
    /// 两个非阻塞发送与接收的组合调用，只有发送阶段非阻塞，接收阶段仍可阻塞。
    /// 消息复制量与 MR、附带能力的数量有关；至多四个 MR 且不带能力的消息，
    /// 满足 IPC 快速路径的数据条件，是否进入快速路径还取决于能力、线程和调度状态。
    ///
    /// # 编号
    ///
    /// 编号从 0 连续递增，`x8` 保存完整的 `u64` 编号。编号与内核配置和板型无关。
    /// 内核检查完整编号小于 [`Syscall::COUNT`] 后，可直接用编号作为分派下标。
    ///
    /// [`Syscall::try_from`] 对范围外的值返回 `None`，
    /// 内核将它转为未知 syscall 故障，交给线程的故障处理者。
    /// 故障消息须携带 `x0`–`x8`、PC 和 SP，具体布局另行定义。
    /// 故障 PC 指向 `svc` 指令本身，模拟调用后通常需把恢复 PC 加 4；
    /// 原样恢复 PC 会重新执行该调用。
    pub enum Syscall: u64, start = 0, step = 1 {
        /// 发送消息、通知或调用对象。
        ///
        /// ```text
        /// pub fn send(dest: Cap<AnyObject>, info: MessageInfo, mr0: u64, mr1: u64, mr2: u64,
        ///     mr3: u64);
        /// ```
        ///
        /// `dest`（`x0`）指定发送目标，`info`（`x1`）描述发送消息，
        /// `mr0`–`mr3`（`x2`–`x5`）是消息的前四个字，其余消息字和附带能力见通用约定。
        /// 没有返回值，参数寄存器保持原值；返回不表示消息已交付或对象操作成功。
        ///
        /// 发送可以阻塞，具体行为由 `dest` 的对象类型决定。
        ///
        /// 目标或附带能力的地址路径查找失败时转为能力故障；
        /// 目标槽为空、类型或权限无效时，操作错误因没有回复通道而被丢弃。
        Send,
        /// 非阻塞地发送消息、通知或调用对象。
        ///
        /// ```text
        /// pub fn try_send(dest: Cap<AnyObject>, info: MessageInfo, mr0: u64, mr1: u64, mr2: u64,
        ///     mr3: u64);
        /// ```
        ///
        /// `dest`（`x0`）指定发送目标，`info`（`x1`）和 `mr0`–`mr3`（`x2`–`x5`）为发送内容。
        /// 没有返回值，参数寄存器保持原值，不报告消息是否交付。
        ///
        /// 行为与 [`Send`](Syscall::Send) 相同，
        /// 但 endpoint 没有等待中的接收者时丢弃消息，不排入发送队列。
        ///
        /// 查找失败和操作错误均静默丢弃。
        TrySend,
        /// 接收消息或通知，不提供回复对象。
        ///
        /// `pub fn recv(src: Cap<Waitable>) -> (Badge, MessageInfo, u64, u64, u64, u64);`
        ///
        /// `src`（`x0`）指定接收源，可以是 endpoint 或 notification。
        /// 返回 `(badge, info, mr0, mr1, mr2, mr3)`，依次位于 `x0`–`x5`：
        /// 收到消息时，`badge` 是发送方能力上的标识，`info` 描述消息，MR 为消息内容；
        /// 收到通知时，只有 `badge` 有效，值为累积的通知位集合，`x1`–`x5` 保持原值。
        ///
        /// 接收 endpoint 时，线程绑定的 notification 有待处理信号则优先收取；
        /// 否则取优先级最高的发送队列首项，都没有时按优先级排入接收队列并阻塞。
        /// 若收到的是 [`Call`](Syscall::Call)，消息仍交付，但没有回复对象保存调用者，
        /// 调用者被置为 Inactive，不能通过这次调用的正常回复继续执行。
        ///
        /// 接收 notification 时，阻塞到有信号，返回期间各次 signal 的 badge 按位或，
        /// 并清空通知状态。
        ///
        /// 能力路径、类型或 Read 权限无效时转为能力故障。
        Recv,
        /// 非阻塞地接收消息或通知，不提供回复对象。
        ///
        /// `pub fn try_recv(src: Cap<Waitable>) -> (Badge, MessageInfo, u64, u64, u64, u64);`
        ///
        /// `src`（`x0`）指定接收源，可以是 endpoint 或 notification。
        /// 返回 `(badge, info, mr0, mr1, mr2, mr3)`，依次位于 `x0`–`x5`。
        /// 收到消息或通知时，各项含义和有效范围同 [`Recv`](Syscall::Recv)。
        /// 没有消息或信号时，只把 `badge` 写为零，`x1`–`x5` 保持原值；
        /// 零 badge 也可能来自有效消息或通知，须由应用的 badge 约定区分。
        ///
        /// 行为与 [`Recv`](Syscall::Recv) 相同，但没有信号或排队发送者时不等待。
        /// 能力路径、类型或 Read 权限无效时仍转为能力故障。
        TryRecv,
        /// 发出请求并等待回复。
        ///
        /// ```text
        /// pub fn call(dest: Cap<AnyObject>, info: MessageInfo, mr0: u64, mr1: u64, mr2: u64,
        ///     mr3: u64) -> (Badge, MessageInfo, u64, u64, u64, u64);
        /// ```
        ///
        /// `dest`（`x0`）指定调用目标，`info`（`x1`）和 `mr0`–`mr3`（`x2`–`x5`）为请求内容。
        /// 收到回复时，返回 `(badge, info, mr0, mr1, mr2, mr3)`，依次位于 `x0`–`x5`：
        /// `badge` 为零，`info` 和 MR 为回复内容；调用内核对象时，
        /// 回复的 `info.label()` 表示操作结果，成功时 MR 为结果，失败时 MR 为错误详情。
        ///
        /// endpoint 用于请求与回复：没有接收者时先等待接收者，交付后等待回复。
        /// 对端为被动服务端时借出调度上下文，回复时归还。
        /// 除发送所需权限外，endpoint cap 还须有 `Grant` 或 `GrantReply` 权限，
        /// 否则无法建立回复关系，调用者被置为 Inactive。
        ///
        /// 内核对象按其类型和请求的 `label` 执行方法。
        /// notification 和 reply 等目标遵循对象自身的发送语义，
        /// 不建立新的请求回复关系，不等待对端回复。
        ///
        /// 目标或附带能力的地址路径查找失败时转为能力故障，其他操作错误通过回复报告。
        Call,
        /// 接收请求并提供回复对象。
        ///
        /// ```text
        /// pub fn recv_call(src: Cap<Waitable>,
        ///     reply: Cap<Reply>) -> (Badge, MessageInfo, u64, u64, u64, u64);
        /// ```
        ///
        /// `src`（`x0`）指定接收源，`reply`（`x6`）指定保存调用者的回复对象。
        /// `reply` 虽是第二个参数，仍固定放在 `x6`，`x1`–`x5` 不传递输入。
        /// 返回 `(badge, info, mr0, mr1, mr2, mr3)`，依次位于 `x0`–`x5`。
        /// 收到消息时各项含义同 [`Recv`](Syscall::Recv)；
        /// 收到通知时，只有 `badge` 有效，`x1`–`x5` 保持原值。
        ///
        /// 接收行为同 [`Recv`](Syscall::Recv)，
        /// 收到 [`Call`](Syscall::Call) 时把调用者记录在 reply 中，
        /// 服务端随后对该 reply 使用 [`Send`](Syscall::Send) 回复；
        /// 收到普通发送时不建立回复关系。
        ///
        /// 接收 endpoint 时若 reply 仍有未回复的调用者，先拆除旧回复关系，
        /// 将旧调用者置为 Inactive。接收 notification 时不使用 reply。
        ///
        /// 接收源错误按 [`Recv`](Syscall::Recv) 处理，无效 reply 转为能力故障。
        RecvCall,
        /// 非阻塞地接收请求并提供回复对象。
        ///
        /// ```text
        /// pub fn try_recv_call(src: Cap<Waitable>,
        ///     reply: Cap<Reply>) -> (Badge, MessageInfo, u64, u64, u64, u64);
        /// ```
        ///
        /// `src`（`x0`）指定接收源，`reply`（`x6`）指定回复对象，`x1`–`x5` 不传递输入。
        /// 返回 `(badge, info, mr0, mr1, mr2, mr3)`，依次位于 `x0`–`x5`。
        /// 收到消息或通知时，各项含义和有效范围同 [`RecvCall`](Syscall::RecvCall)。
        /// 没有消息或信号时，只把 `badge` 写为零，`x1`–`x5` 保持原值；
        /// 零 badge 不能普遍表示接收失败。
        ///
        /// 行为与 [`RecvCall`](Syscall::RecvCall) 相同，但没有消息或信号时不等待。
        /// reply 的复用规则和能力故障处理也相同，非阻塞不免除这些检查。
        TryRecvCall,
        /// 回复当前请求并接收下一请求。
        ///
        /// ```text
        /// pub fn reply_recv_call(src: Cap<Waitable>, info: MessageInfo, mr0: u64, mr1: u64,
        ///     mr2: u64, mr3: u64, reply: Cap<Reply>) -> (Badge, MessageInfo, u64, u64, u64, u64);
        /// ```
        ///
        /// `src`（`x0`）指定下一次接收的来源，`info`（`x1`）和 MR（`x2`–`x5`）为当前回复内容。
        /// `reply`（`x6`）先用于回复当前调用者，再用于保存下一次调用者；`x7` 不参与此调用。
        /// 返回 `(badge, info, mr0, mr1, mr2, mr3)`，依次位于 `x0`–`x5`，
        /// 表示下一次接收的结果，各项含义和有效范围同 [`RecvCall`](Syscall::RecvCall)。
        /// 收到通知时，只有 `badge` 有效，`x1`–`x5` 保留发送阶段的输入值。
        ///
        /// 一次陷入完成回复和下一次带回复对象的接收。
        /// 被动服务端归还调度上下文后直接进入接收等待，
        /// 无须借助自身预算返回用户态再调用接收。
        ///
        /// 回复错误没有回复通道，接收错误按 [`RecvCall`](Syscall::RecvCall) 处理。
        ReplyRecvCall,
        /// 非阻塞发送后接收请求，并提供回复对象。
        ///
        /// ```text
        /// pub fn try_send_recv_call(src: Cap<Waitable>, info: MessageInfo, mr0: u64, mr1: u64,
        ///     mr2: u64, mr3: u64, reply: Cap<Reply>,
        ///     dest: Cap<AnyObject>) -> (Badge, MessageInfo, u64, u64, u64, u64);
        /// ```
        ///
        /// `src`（`x0`）指定接收源，`info`（`x1`）和 MR（`x2`–`x5`）为发送内容。
        /// `reply`（`x6`）指定接收时使用的回复对象，`dest`（`x7`）指定发送目标。
        /// 返回 `(badge, info, mr0, mr1, mr2, mr3)`，依次位于 `x0`–`x5`，
        /// 表示接收阶段的结果，各项含义和有效范围同 [`RecvCall`](Syscall::RecvCall)。
        /// 收到通知时，只有 `badge` 有效，`x1`–`x5` 保留发送阶段的输入值。
        ///
        /// 一次陷入先尝试向 `dest` 发送，再从 `src` 接收并提供 `reply`。
        /// 发送不等待接收者，接收仍可阻塞；返回值不报告发送是否成功。
        ///
        /// 组合发送允许将当前调度上下文交给无调度上下文的 endpoint 接收者。
        /// 发送阶段禁止调用 `TCB`、`CNode`、`DomainSet`、`SchedControl` 和 `SchedContext`，
        /// 这些限制沿用 seL4 MCS。
        ///
        /// 发送错误静默丢弃，接收错误按 [`RecvCall`](Syscall::RecvCall) 处理。
        TrySendRecvCall,
        /// 非阻塞发送后接收，不提供回复对象。
        ///
        /// ```text
        /// pub fn try_send_recv(src: Cap<Waitable>, info: MessageInfo, mr0: u64, mr1: u64,
        ///     mr2: u64, mr3: u64,
        ///     dest: Cap<AnyObject>) -> (Badge, MessageInfo, u64, u64, u64, u64);
        /// ```
        ///
        /// `src`（`x0`）指定接收源，`info`（`x1`）和 MR（`x2`–`x5`）为发送内容。
        /// `dest` 固定放在 `x7`，`x6` 不参与此调用，不能按参数顺序把 `dest` 放进 `x6`。
        /// 返回 `(badge, info, mr0, mr1, mr2, mr3)`，依次位于 `x0`–`x5`，
        /// 表示接收阶段的结果，各项含义和有效范围同 [`Recv`](Syscall::Recv)。
        /// 收到通知时，只有 `badge` 有效，`x1`–`x5` 保留发送阶段的输入值。
        ///
        /// 一次陷入先尝试发送，再执行不带回复对象的接收。
        /// 发送阶段的调度上下文移交与目标限制同 [`TrySendRecvCall`](Syscall::TrySendRecvCall)，
        /// 接收按 [`Recv`](Syscall::Recv) 处理，仍可阻塞；返回值不报告发送是否成功。
        ///
        /// 发送错误静默丢弃，接收错误按 [`Recv`](Syscall::Recv) 处理。
        TrySendRecv,
        /// 放弃当前补充片剩余预算。
        ///
        /// `pub fn yield_budget();`
        ///
        /// 没有参数和返回值，参数寄存器保持原值。
        ///
        /// 阻塞到后续预算补充后才能继续运行，用于表示本周期工作已完成。
        /// 此调用放弃预算，不是仅把当前线程移到同优先级队列末尾。
        YieldBudget,
    }
}

impl Syscall {
    /// 已定义的调用数量，也是系统调用编号的排他上界。
    ///
    /// 此常量描述编译期 ABI，不是运行时能力探测结果。
    pub const COUNT: usize = Self::ALL.len();
}
