//! 生成不同 MR 数量的 IPC 调用桩，供消息传输和能力调用复用。

/// 在调用处生成一组公开的 IPC 函数。
///
/// 第一项选择 `send`、`recv` 或 `exchange`。
/// 逗号前写函数名前缀，逗号后写 `Syscall` 枚举项。
/// 方括号内按 `"寄存器" => 参数名: 类型` 列出固定参数。
/// 固定参数按声明顺序进入签名，并通过 `value()` 取得写入寄存器的值。
/// 发送的 MR 参数以 `u64` 追加在固定参数之后，依次使用 `x2`–`x5`。
///
/// `send` 生成 `send0` 到 `send4`，数字表示传入的寄存器 MR 数量。
/// 例如 `send2(dest, info, mr0, mr1)` 返回 `()`。
///
/// ```text
/// define_ipc! {
///     send
///     /// 发送消息。
///     send, Send;
///     ["x0" => dest: Cap<AnyObject>, "x1" => info: MessageInfo]
/// }
/// ```
///
/// `recv` 生成 `recv0` 到 `recv4`，数字表示保留的寄存器 MR 数量。
/// 例如 `recv2(src)` 返回 `(badge, info, mr0, mr1)`。
///
/// ```text
/// define_ipc! {
///     recv
///     /// 接收消息。
///     recv, Recv;
///     ["x0" => src: Cap<Waitable>]
/// }
/// ```
///
/// `exchange` 为每对收发数量生成一个函数。前缀后的文字插在两个数字之间。
/// 例如 `call2_1(dest, info, mr0, mr1)` 返回 `(badge, info, reply_mr0)`。
///
/// ```text
/// define_ipc! {
///     exchange
///     /// 发送请求并接收回复。
///     call _, Call;
///     ["x0" => dest: Cap<AnyObject>, "x1" => info: MessageInfo]
/// }
/// ```
///
/// `exchange` 的拼接文字也可以是 `_recv_call`，例如生成 `reply2_recv_call1`。
/// 可在固定参数列表后追加 `; full_input [#[属性]]`，
/// 将属性加到所有传入四个 MR 的变体。声明中的文档应用到整个函数族。
macro_rules! define_ipc {
    (send $(#[$doc:meta])* $name:ident, $op:ident; $fixed:tt) => {
        $crate::sys::define_ipc!(@counts [@send [$(#[$doc])*] $name $op $fixed]);
    };
    (recv $(#[$doc:meta])* $name:ident, $op:ident; $fixed:tt) => {
        $crate::sys::define_ipc!(@counts [@recv [$(#[$doc])*] $name $op $fixed]);
    };
    (
        exchange $(#[$doc:meta])* $name:ident $infix:tt, $op:ident;
        $fixed:tt $(; full_input $full_input:tt)?
    ) => {
        $crate::sys::define_ipc!(
            @counts [@exchange [$(#[$doc])*] $name $infix $op $fixed] $($full_input)?
        );
    };

    // 收发各选一行。例如 "x2" => mr0 => out0 给出写入 x2 的参数和取回 x2 的变量。
    // 末尾列出仍可能被内核改写的寄存器，交给 syscall! 的丢弃组。
    (@counts [$($context:tt)*] $($full_input:tt)?) => {
        $crate::sys::define_ipc!($($context)*; 0 [] ["x2", "x3", "x4", "x5"]);
        $crate::sys::define_ipc!($($context)*; 1 ["x2" => mr0 => out0] ["x3", "x4", "x5"]);
        $crate::sys::define_ipc!($($context)*; 2 ["x2" => mr0 => out0, "x3" => mr1 => out1] ["x4", "x5"]);
        $crate::sys::define_ipc!(
            $($context)*; 3 ["x2" => mr0 => out0, "x3" => mr1 => out1, "x4" => mr2 => out2] ["x5"]
        );
        $crate::sys::define_ipc!(
            $($context)*; 4 ["x2" => mr0 => out0, "x3" => mr1 => out1, "x4" => mr2 => out2, "x5" => mr3 => out3] []
            $($full_input)?
        );
    };

    (
        @send [$(#[$doc:meta])*] $name:ident $op:ident
        [$($reg:tt => $arg:ident: $ty:ty),+]; $count:literal
        [$($mr_reg:tt => $mr:ident => $ignored:ident),*] $discard:tt
    ) => {
        $(#[$doc])*
        #[inline(always)]
        pub unsafe fn ${concat($name, $count)}($($arg: $ty,)+ $($mr: u64,)*) {
            use moa_uapi::Syscall;

            $crate::sys::syscall!(
                Syscall::$op.value(),
                [$($reg => $arg.value(),)+ $($mr_reg => $mr,)*],
                [], [] => ()
            );
        }
    };
    (
        @recv [$(#[$doc:meta])*] $name:ident $op:ident $fixed:tt;
        $count:literal $received:tt $discard:tt
    ) => {
        $crate::sys::define_ipc!(
            @receive [$(#[$doc])*] ${concat($name, $count)} $op
            $fixed [] $received $discard
        );
    };
    (
        @exchange [$(#[$doc:meta])*] $name:ident $infix:tt $op:ident $fixed:tt;
        $sent_count:literal $sent:tt $discard:tt $([$(#[$full_input:meta])*])?
    ) => {
        $crate::sys::define_ipc!(
            @counts [
                @exchange_result [$(#[$doc])* $($(#[$full_input])*)?]
                $name $infix $op $fixed $sent_count $sent
            ]
        );
    };
    (
        @exchange_result $attrs:tt $name:ident $infix:tt $op:ident $fixed:tt
        $sent_count:literal $sent:tt; $recv_count:literal $received:tt $discard:tt
    ) => {
        $crate::sys::define_ipc!(
            @receive $attrs ${concat($name, $sent_count, $infix, $recv_count)} $op
            $fixed $sent $received $discard
        );
    };

    (
        @receive [$(#[$doc:meta])*] $name:ident $op:ident
        [$($reg:tt => $arg:ident: $ty:ty),+]
        [$($mr_reg:tt => $mr:ident => $ignored:ident),*]
        [$($out_reg:tt => $ignored_output:ident => $out:ident),*]
        [$($discard:tt),*]
    ) => {
        $(#[$doc])*
        #[inline(always)]
        pub unsafe fn $name($($arg: $ty,)+ $($mr: u64,)*)
            -> (
                $crate::ipc::Badge,
                $crate::ipc::MessageInfo,
                $($crate::sys::define_ipc!(@word $out),)*
            )
        {
            use moa_uapi::Syscall;

            $crate::sys::syscall!(
                Syscall::$op.value(),
                [$($reg => $arg.value(),)+ $($mr_reg => $mr,)*],
                ["x0" => badge, "x1" => reply_info, $($out_reg => $out,)*],
                [$($discard),*]
                => (
                    $crate::ipc::Badge::from(badge),
                    $crate::ipc::MessageInfo::from(reply_info),
                    $($out,)*
                )
            )
        }
    };
    (@word $out:ident) => { u64 };
}

pub(crate) use define_ipc;
