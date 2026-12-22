//! 能力地址与 Rust 类型标记。
//!
//! 标记不携带数据，也不表示已获得相应能力。
//! 标记分为两类：对应实际内核对象的对象类型，以及描述接口接受范围的能力类别。
//! [`Waitable`]、[`SchedBindable`] 和 [`AnyObject`] 属于能力类别，不对应独立内核对象。
//! 改变能力类别标记不改变能力地址、实际对象类型或权限。

use core::fmt;
use core::hash::{Hash, Hasher};
use core::marker::PhantomData;

macro_rules! cap_markers {
    ($($(#[$meta:meta])* $name:ident,)+) => {
        $(
            $(#[$meta])*
            #[derive(Debug)]
            pub enum $name {}
        )+
    };
}

/// 供 UAPI 标记和内核枚举展开的能力清单。
/// 声明顺序对应当前内核标签的编号。
#[doc(hidden)]
#[macro_export]
macro_rules! object_capabilities {
    ($define:ident) => {
        $define! {
            /// 尚未重类型化的物理内存。
            ///
            /// 接受 [`UntypedOp`](crate::UntypedOp) 定义的对象方法。
            Untyped,
            /// 存放能力槽的节点。
            ///
            /// 接受 [`CNodeOp`](crate::CNodeOp) 定义的槽位操作。
            CNode,
            /// 线程控制块。
            ///
            /// 接受 [`TcbOp`](crate::TcbOp) 定义的对象方法。
            Tcb,
            /// 可绑定一个线程的硬件调试上下文。
            ///
            /// 接受 [`DebugContextOp`](crate::DebugContextOp) 方法。
            DebugContext,
            /// 线程的 FP/SIMD 寄存器现场。
            ///
            /// 接受 [`FpContextOp`](crate::FpContextOp) 方法。
            FpContext,
            /// 同步 IPC 会合点。
            ///
            /// Endpoint 没有对象方法 label；消息 label 由应用协议解释。
            /// 发送与调用通过 `Cap::erase()` 作为 syscall 目标，
            /// 接收通过 `into()` 转为 `Cap<Waitable>`。
            /// 这些转换只改变 Rust 标记，实际权限仍由内核检查。
            ///
            /// 发送要求 [`CapRights::WRITE`](crate::CapRights::WRITE)，
            /// 接收要求 [`CapRights::READ`](crate::CapRights::READ)。
            /// 传递附带能力还要求发送 cap 的 Grant 权限；
            /// 建立 Call 回复关系要求 Grant 或 `GrantReply`。
            /// `GrantReply` 只允许建立回复关系，不允许附带能力转移。
            /// Mint 可从 badge 为零的源能力设置新 badge，复制保持 badge，权限只能减弱。
            ///
            /// - [`Syscall::Send`](crate::Syscall::Send)：交付给优先级最高的队首接收者，
            ///   无接收者时按优先级进入发送队列；同优先级按到达顺序排列。不借出调度上下文。
            /// - [`Syscall::TrySend`](crate::Syscall::TrySend)：
            ///   有接收者就交付，否则丢弃，不返回交付状态。
            /// - [`Syscall::Call`](crate::Syscall::Call)：等待接收者，交付后等待回复。
            ///   接收方提供 Reply 且发送 cap 有 Grant 或 `GrantReply` 时才建立回复关系；
            ///   否则消息仍交付，但调用者进入 Inactive。被动接收方可借用调用者的 SC。
            /// - [`Recv`](crate::Syscall::Recv) 与 [`TryRecv`](crate::Syscall::TryRecv)：
            ///   先收取绑定 Notification 的待处理信号，否则取优先级最高的队首发送者。
            ///   二者都不提供 Reply，不能完成正常的 Call 回复协议。
            /// - [`RecvCall`](crate::Syscall::RecvCall)、
            ///   [`TryRecvCall`](crate::Syscall::TryRecvCall)：按相同接收规则处理，
            ///   并用 `x6` 指定的 Reply 保存调用关系。
            ///
            /// 组合 syscall 的先后次序、调度上下文转交规则以及是否等待由各自契约规定。
            /// 消息交付不保证接收线程立即运行，仍需满足预算和调度条件。
            ///
            /// 接收 badge 来自发送方 Endpoint 能力；有效 MR 数量以回复 `MessageInfo` 为准。
            /// 消息最多 122 个字，已包含寄存器中的前四个字，内存部分为 `msg[4..122]`。
            /// 任意一方缺少对应方向可访问的 IPC buffer 时，消息只交付可用的寄存器部分。
            ///
            /// 附带能力最多三个，按顺序处理。若附带 Endpoint 指向本次通信的同一对象，
            /// 内核只把它的 badge 写入接收 buffer 的 `caps_or_badges[i]`，
            /// 并设置 `caps_unwrapped` 的相应位，不占接收能力槽。
            /// 其他能力通过接收路径指定的唯一空槽派生，因此一次消息最多实际安装一个能力。
            /// 遇到无法派生或没有可用接收槽时停止后续能力处理；消息数据仍可交付，
            /// `extra_caps` 表示已处理的前缀数量，不能把能力转移当作全有或全无的事务。
            ///
            /// IPC 不以 `ErrorCode` 统一返回错误；
            /// 查找故障、无效权限和非阻塞发送丢弃遵循 syscall 契约。
            /// 最终删除 Endpoint 会取消其排队 IPC；
            /// [`CancelBadgedSends`](crate::CNodeOp::CancelBadgedSends) 可按 badge 取消排队发送。
            /// 复制量受消息长度限制，队列操作受等待线程数量影响，阻塞等待没有固定时间上限。
            Endpoint,
            /// 异步通知对象，累积 64 位 badge 标志。
            ///
            /// Notification 没有对象方法 label。
            /// 发送要求 [`CapRights::WRITE`](crate::CapRights::WRITE)，
            /// 接收要求 [`CapRights::READ`](crate::CapRights::READ)，
            /// Grant 和 `GrantReply` 不参与权限检查。
            /// Mint 可从零 badge 源能力设置新 badge，后续副本共享同一个通知状态。
            ///
            /// 对此能力用 [`Send`](crate::Syscall::Send) 或 [`TrySend`](crate::Syscall::TrySend)，
            /// 即发送一次信号；通常以 `MessageInfo::new(0, 0)` 和零 MR 调用。
            /// 信号只使用 cap 的 badge，不传输消息或附带能力；发送不等待接收者。
            /// 没有等待者时进入待处理状态，再次发送把 badge 按位或入已有值；
            /// 有等待者时唤醒优先级最高的队首线程，同优先级按到达顺序排列。
            /// 对 Notification 使用 Call 也只执行发送行为，不建立新的回复关系。
            ///
            /// [`Syscall::Recv`](crate::Syscall::Recv) 读取并清空待处理状态，没有信号时排队等待；
            /// [`Syscall::TryRecv`](crate::Syscall::TryRecv) 不等待，没有信号时返回零 badge。
            /// 两者均只写 `x0`，`x1`–`x5` 保持原值。零 badge 的有效信号仍会改变通知状态并唤醒线程，
            /// 因此零不能普遍用作失败标识。重复信号合并，不记录精确次数。
            /// 带 Reply 的接收 syscall 也可等待 Notification，但不会使用 Reply 保存调用关系。
            ///
            /// [`TcbOp::BindNotification`](crate::TcbOp::BindNotification) 可将它绑定到一个线程。
            /// 绑定后只有该线程能直接接收它；其他线程即使持 Read 能力，接收也转为能力故障。
            /// 信号可唤醒绑定线程的 Endpoint 接收等待，不能打断它的 Call 回复等待。
            /// [`SchedContextOp::Bind`](crate::SchedContextOp::Bind) 可另外绑定一个 SC，
            /// 在唤醒无 SC 的线程时借出可用预算；再次阻塞等待时按接收规则归还。
            /// 这两种绑定分别表示接收归属和预算来源，互不代替。
            ///
            /// 中断 handler 通过绑定带 badge 的 Notification 报告中断，
            /// 设备状态和 Ack 仍由驱动处理。
            /// 最终删除对象取消通知等待并解除绑定。队列操作和调度状态影响执行时间，
            /// 非阻塞发送不表示一定在固定时间内返回用户态。
            Notification,
            /// 保存一次调用关系及调度上下文借用链的回复对象。
            ///
            /// Reply 是可从 Untyped 创建的独立内核对象，没有对象方法 label。
            /// 多份 Reply 能力引用同一对象、共享当前调用关系；
            /// 复制 Rust 的 `Cap<Reply>` 只复制地址。
            /// 接收方通过 [`RecvCall`](crate::Syscall::RecvCall) 等带 Reply 的 syscall 提供该对象，
            /// 收到 Call 或故障调用时由内核记录调用者。收到普通发送不建立回复关系。
            /// 用仍有旧调用者的 Reply 再次接收 Endpoint，会先取消旧关系并使旧调用者 Inactive，
            /// 即使这次非阻塞接收没有收到新请求，也不能保留原调用关系。
            ///
            /// 对 Reply 用 [`Send`](crate::Syscall::Send) 或 [`TrySend`](crate::Syscall::TrySend)，
            /// 将消息交付给所记录的、正在等待回复的调用者，然后消耗这一次回复关系。
            /// 消息 label 由应用回复协议解释；普通回复的接收 badge 固定为零。
            /// 没有待回复调用者时为空操作，不等待未来调用者，也不报告“回复不存在”。
            /// Reply 的 Grant 权限控制能否转移附带能力，其余 `CapRights` 位不限制回复操作。
            /// 普通回复沿用 Endpoint 的消息长度和单接收槽规则，但不会展开 Endpoint badge。
            /// 故障回复按相应故障协议解释，可能恢复寄存器或保持线程停止，不能当作普通 IPC 载荷。
            ///
            /// 回复处于 SC 借用链顶端且调用者尚无其他 SC 时，归还借来的 SC。
            /// 乱序回复、取消关系或另行绑定 SC 会影响归还路径，
            /// 不能把任意 Reply Send 视为无条件归还。
            /// 对 Reply 使用 Call 也只执行回复，不建立新的请求回复关系。
            /// 被动服务端通常使用 [`Syscall::ReplyRecvCall`](crate::Syscall::ReplyRecvCall)，
            /// 以一次陷入完成回复和接收，避免归还 SC 后缺少预算执行下一次用户态调用。
            ///
            /// 最后一份 Reply 能力删除时取消对象上尚存的调用或接收等待，不删除通信双方的 TCB。
            /// 回复消息长度影响复制耗时，回复后的实际运行顺序由 SC、优先级和调度域决定。
            Reply,
            /// 配置处理器时间预算的控制能力。
            ///
            /// 接受 [`SchedControlOp`](crate::SchedControlOp) 定义的对象方法。
            SchedControl,
            /// 调度预算与补充状态。
            ///
            /// 接受 [`SchedContextOp`](crate::SchedContextOp) 定义的对象方法。
            SchedContext,
            /// 配置调度域的控制能力。
            ///
            /// 接受 [`DomainControlOp`](crate::DomainControlOp) 定义的对象方法。
            DomainControl,
            /// 领取中断处理能力的控制能力。
            ///
            /// 接受 [`IrqControlOp`](crate::IrqControlOp) 定义的对象方法。
            IrqControl,
            /// 特定中断的处理能力。
            ///
            /// 通过 [`Retype`](crate::UntypedOp::Retype) 创建，
            /// 经 [`IrqControlOp::ConfigureHandler`](crate::IrqControlOp::ConfigureHandler) 启用。
            /// 最后一份能力删除时，内核解除通知绑定并释放 INTID 的领取状态。
            /// 普通中断由内核屏蔽，LPI 由驱动事先屏蔽设备侧向量。
            /// 接受 [`IrqHandlerOp`](crate::IrqHandlerOp) 定义的对象方法。
            IrqHandler,
            /// 向固定的逻辑 CPU 集合发送指定核间中断（IPI）的能力。
            ///
            /// 通过 [`Retype`](crate::UntypedOp::Retype) 创建，
            /// 经 [`ConfigureIpiSignal`](crate::IrqControlOp::ConfigureIpiSignal) 启用。
            /// 配置时固定中断编号与目标集合。
            /// 发送给集合中在线或正在挂起的核。
            /// `IpiSignal` 没有对象方法 label，也不使用 `CapRights` 的四位权限掩码。
            /// 能力副本保留相同的目标集合和中断编号。多组目标使用共享的后备内存。
            /// 接收端的 handler 独立领取。
            /// 撤销后备 Untyped 将移除这些能力。最后一份能力删除后，后备内存可再次使用。
            ///
            /// 对能力使用 [`Send`](crate::Syscall::Send) 或 [`TrySend`](crate::Syscall::TrySend)，
            /// 即可发送 IPI。通常以 `MessageInfo::new(0, 0)` 和零 MR 调用。
            /// 消息 label 和 MR 不作为中断参数，不传递附带能力或 badge，不等待远端处理或确认。
            /// Call 也只触发发送，不建立远端回复关系。
            /// 向同一核重复触发同一编号时，中断控制器可能合并触发。
            ///
            /// 中断触发不代替共享数据的发布协议；
            /// 核间通信仍须由双方约定内存顺序、缓存维护与应答机制。
            /// 能力查找及调用错误按 syscall 契约处理。寄存器写入开销和远端响应时间须分别评估。
            IpiSignal,
            /// 配置 ASID 池的控制能力。
            ///
            /// 接受 [`AsidControlOp`](crate::AsidControlOp) 定义的对象方法。
            AsidControl,
            /// 分配地址空间标识符的池。
            ///
            /// 通过 [`Retype`](crate::UntypedOp::Retype) 创建，
            /// 经 [`AsidControlOp::ConfigurePool`](crate::AsidControlOp::ConfigurePool) 启用。
            /// 接受 [`AsidPoolOp`](crate::AsidPoolOp) 定义的对象方法。
            AsidPool,
            /// 代表地址空间的根页表。
            ///
            /// 接受 [`VSpaceOp`](crate::VSpaceOp) 定义的对象方法。
            VSpace,
            /// 非根级页表。
            ///
            /// 接受 [`PageTableOp`](crate::PageTableOp) 定义的对象方法。
            PageTable,
            /// 一页物理内存。
            ///
            /// 接受 [`FrameOp`](crate::FrameOp) 定义的对象方法。
            Frame,
            /// 本核和整机电源管理能力。
            ///
            /// 各核根任务从初始 [`PowerControl`](crate::InitialCap::PowerControl) 获得完整权限。
            /// Copy 或 Mint 按源权限与请求掩码的交集派生副本。
            /// 方法分组见 [`required_right`](crate::PowerControlOp::required_right)。
            PowerControl,
            /// 本核性能计数器的配置权限。
            ///
            /// 每个根任务均获得此能力，接受 [`PmuControlOp`](crate::PmuControlOp) 方法。
            PmuControl,
            /// 经控制能力配置的本核线程或整核 `PMUv3` 计数上下文。
            ///
            /// 接受 [`PmuContextOp`](crate::PmuContextOp) 方法。
            PmuContext,
        }
    };
}

object_capabilities!(cap_markers);

// Rust 接口接受的能力类别，不增加内核对象类型。
cap_markers! {
    /// 接收源能力类别：[`Endpoint`] 或 [`Notification`]。
    Waitable,
    /// 调度上下文绑定目标的能力类别：[`Tcb`] 或 [`Notification`]。
    SchedBindable,
    /// 任意对象能力类别，用作发送或调用操作的目标。
    AnyObject,
}

/// 调用者能力空间中的地址，占一个 64 位字。
///
/// `T` 表示调用方期望的对象类型，不保存 Rust 对象，也不证明能力有效或拥有所需权限。
/// 内核始终检查能力路径、实际对象类型和权限。复制此值只复制地址，不派生内核能力，
/// 也不保活目标对象；同一个整数在不同能力空间中可以指向不同对象。
#[repr(transparent)]
pub struct Cap<T> {
    val: u64,
    marker: PhantomData<fn() -> T>,
}

impl<T> Cap<T> {
    /// 从完整的 64 位能力地址构造，不检查目标类型或权限。
    ///
    /// 能力类别转换使用 `into()`；本方法只接受 `u64` 地址。
    #[inline(always)]
    pub const fn from(val: u64) -> Self {
        Self { val, marker: PhantomData }
    }

    /// 返回能力地址。
    #[inline(always)]
    pub const fn value(self) -> u64 {
        self.val
    }

    /// 去除具体对象类型标记，用于接受任意对象的发送与调用操作。
    #[inline(always)]
    pub const fn erase(self) -> Cap<AnyObject> {
        Cap::from(self.val)
    }
}

impl<T> Copy for Cap<T> {}

impl<T> Clone for Cap<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> fmt::Debug for Cap<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Cap").field(&self.val).finish()
    }
}

impl<T> PartialEq for Cap<T> {
    fn eq(&self, other: &Self) -> bool {
        self.val == other.val
    }
}

impl<T> Eq for Cap<T> {}

impl<T> Hash for Cap<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.val.hash(state);
    }
}

impl From<Cap<Endpoint>> for Cap<Waitable> {
    fn from(cap: Cap<Endpoint>) -> Self {
        Self::from(cap.value())
    }
}

impl From<Cap<Notification>> for Cap<Waitable> {
    fn from(cap: Cap<Notification>) -> Self {
        Self::from(cap.value())
    }
}

impl From<Cap<Tcb>> for Cap<SchedBindable> {
    fn from(cap: Cap<Tcb>) -> Self {
        Self::from(cap.value())
    }
}

impl From<Cap<Notification>> for Cap<SchedBindable> {
    fn from(cap: Cap<Notification>) -> Self {
        Self::from(cap.value())
    }
}
