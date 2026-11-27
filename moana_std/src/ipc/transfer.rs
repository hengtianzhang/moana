//! Endpoint 传输函数族及各调用的参数约定。

macro_rules! define_transfers {
    () => {
        $crate::sys::define_ipc! {
            send
            /// 向 endpoint 发送消息。交付状态由应用协议处理。
            ///
            /// # Safety
            ///
            /// `info.nr_mrs().min(4)` 须小于或等于传入的 MR 参数数量。
            /// MR4 起的消息字和附带能力须提前写入已绑定的 IPC buffer。
            /// 内核访问的缓冲区须有效、已初始化且独占。
            /// 调用前须结束对缓冲区的 Rust 借用。
            /// 能力操作须维护存活的 Rust 内存、引用及线程上下文不变量。
            send, Send;
            ["x0" => dest: Cap<Endpoint>, "x1" => info: MessageInfo]
        }

        $crate::sys::define_ipc! {
            send
            /// 非阻塞发送消息。返回值为 `()`，交付状态由应用协议处理。
            ///
            /// # Safety
            ///
            /// 同对应 MR 数量的发送函数，见 [`send0`]。
            try_send, TrySend;
            ["x0" => dest: Cap<Endpoint>, "x1" => info: MessageInfo]
        }

        $crate::sys::define_ipc! {
            send
            /// 向回复对象中保存的调用者发送回复。
            ///
            /// # Safety
            ///
            /// 发送要求见 [`send0`]，按本函数的 MR 参数数量检查消息头。
            /// 调用者须维护回复关系及其调度上下文不变量。
            reply, Send;
            ["x0" => dest: Cap<Reply>, "x1" => info: MessageInfo]
        }

        $crate::sys::define_ipc! {
            recv
            /// 接收消息，返回 badge、消息头及函数名指定数量的寄存器 MR。
            ///
            /// 消息头记录本次实际交付的 MR 数量。收到通知时只有 badge 有效。
            /// MR4 起的消息字和接收的能力由内核写入缓冲区。
            /// 具体行为见 [`moa_uapi::Syscall::Recv`]。
            ///
            /// # Safety
            ///
            /// 内核访问的缓冲区须有效、已初始化且独占，调用前须结束对它的 Rust 借用。
            /// 接收路径须指向允许写入的能力槽。
            /// 能力操作须维护存活的 Rust 内存、引用及线程上下文不变量。
            recv, Recv;
            ["x0" => src: Cap<Waitable>]
        }

        $crate::sys::define_ipc! {
            recv
            /// 非阻塞接收消息。没有消息或信号时只有零 badge 有效。
            ///
            /// 零 badge 的含义仍须由应用约定区分。
            ///
            /// # Safety
            ///
            /// 同 [`recv0`]。
            try_recv, TryRecv;
            ["x0" => src: Cap<Waitable>]
        }

        $crate::sys::define_ipc! {
            recv
            /// 接收请求，在回复对象中保存调用者。
            ///
            /// # Safety
            ///
            /// 同 [`recv0`]。调用者须维护回复关系及其调度上下文不变量。
            recv_call, RecvCall;
            ["x0" => src: Cap<Waitable>, "x6" => reply: Cap<Reply>]
        }

        $crate::sys::define_ipc! {
            recv
            /// 非阻塞接收请求，在回复对象中保存调用者。结果的有效范围同 [`try_recv0`]。
            ///
            /// # Safety
            ///
            /// 同 [`recv_call0`]。
            try_recv_call, TryRecvCall;
            ["x0" => src: Cap<Waitable>, "x6" => reply: Cap<Reply>]
        }

        $crate::sys::define_ipc! {
            exchange
            /// 调用 endpoint 或内核对象。带类型的能力可通过 [`Cap::erase`] 传入。
            ///
            /// 函数名中的两个数字依次表示发送和保留的寄存器 MR 数量。
            /// 收到回复时返回 badge、消息头及指定的 MR 前缀。
            /// 内核对象的回复以 `info.label()` 表示执行结果。
            /// 通知和回复对象使用发送语义，返回值无回复含义。
            /// 具体行为见 [`moa_uapi::Syscall::Call`]。
            ///
            /// # Safety
            ///
            /// 请求按本函数的 MR 参数数量满足 [`send0`] 的发送要求。
            /// 回复须满足 [`recv0`] 的接收要求。
            call _, Call;
            ["x0" => dest: Cap<AnyObject>, "x1" => info: MessageInfo]
        }

        $crate::sys::define_ipc! {
            exchange
            /// 在一次 SVC 中回复调用者并接收下一请求。
            ///
            /// 两个数字依次表示回复和接收的寄存器 MR 数量。
            ///
            /// # Safety
            ///
            /// 回复按本函数的 MR 参数数量满足 [`reply0`] 的发送要求。
            /// 接收须满足 [`recv_call0`] 的安全条件。
            reply _recv_call, ReplyRecvCall;
            ["x0" => src: Cap<Waitable>, "x1" => info: MessageInfo, "x6" => reply: Cap<Reply>]
        }

        $crate::sys::define_ipc! {
            exchange
            /// 在一次 SVC 中尝试发送并接收消息。接收阶段可以阻塞。
            ///
            /// 两个数字依次表示发送和接收的寄存器 MR 数量。返回值描述接收结果。
            ///
            /// # Safety
            ///
            /// 发送按本函数的 MR 参数数量满足 [`send0`] 的发送要求。
            /// 接收须满足 [`recv0`] 的安全条件。
            try_send _recv, TrySendRecv;
            [
                "x0" => src: Cap<Waitable>,
                "x1" => info: MessageInfo,
                "x7" => dest: Cap<Endpoint>
            ]
        }

        $crate::sys::define_ipc! {
            exchange
            /// 在一次 SVC 中尝试发送并接收请求，在回复对象中保存调用者。
            ///
            /// 两个数字依次表示发送和接收的寄存器 MR 数量。接收阶段可以阻塞。
            ///
            /// # Safety
            ///
            /// 发送按本函数的 MR 参数数量满足 [`send0`] 的发送要求。
            /// 接收须满足 [`recv_call0`] 的安全条件。
            try_send _recv_call, TrySendRecvCall;
            [
                "x0" => src: Cap<Waitable>,
                "x1" => info: MessageInfo,
                "x6" => reply: Cap<Reply>,
                "x7" => dest: Cap<Endpoint>
            ];
            full_input [
                #[expect(clippy::too_many_arguments, reason = "完整调用的参数分别对应 x0 到 x7")]
            ]
        }
    };
}

pub(crate) use define_transfers;
