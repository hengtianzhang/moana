//! Generate IPC stubs for different MR counts, reusable for message transfer and capability calls.

/// Generate a set of public IPC functions at the call site.
///
/// First choose `send`, `recv`, or `exchange`.
/// Write the function name prefix before the comma, and the `Syscall` enum item after the comma.
/// List fixed arguments in square brackets as `"register" => name: type`.
/// Fixed arguments appear in the signature in declaration order. Each argument's `value()` supplies
/// the value written to its register.
/// Append outgoing MRs as `u64` arguments after the fixed arguments, using `x2`–`x5` in order.
///
/// `send` generates `send0` through `send4`. The number counts outgoing MRs passed in registers.
/// For example, `send2(dest, info, mr0, mr1)` returns `()`.
///
/// ```text
/// define_ipc! {
///     send
///     /// Send a message.
///     send, Send;
///     ["x0" => dest: Cap<AnyObject>, "x1" => info: MessageInfo]
/// }
/// ```
///
/// `recv` generates `recv0` through `recv4`. The number counts incoming MRs retained from
/// registers.
/// For example, `recv2(src)` returns `(badge, info, mr0, mr1)`.
///
/// ```text
/// define_ipc! {
///     recv
///     /// Receive a message.
///     recv, Recv;
///     ["x0" => src: Cap<Waitable>]
/// }
/// ```
///
/// `exchange` generates a function for each pair of receive and transmit counts. Text following the
/// prefix is inserted between the two numbers.
/// For example, `call2_1(dest, info, mr0, mr1)` returns `(badge, info, reply_mr0)`.
///
/// ```text
/// define_ipc! {
///     exchange
///     /// Send a request and receive a reply.
///     call _, Call;
///     ["x0" => dest: Cap<AnyObject>, "x1" => info: MessageInfo]
/// }
/// ```
///
/// The concatenated string for `exchange` can also be `_recv_call`, for example generating
/// `reply2_recv_call1`.
/// Append `; full_input [#[attribute]]` after the fixed arguments to apply an attribute to every
/// variant that passes all four MRs. Documentation on the declaration applies to the entire family.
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

    // One entry per transmit or receive. For example, "x2" => mr0 => out0 specifies the parameters
    // for writing to x2 and the variable for retrieving x2. Listed at the end are registers that
    // may still be modified by the kernel, passed to the syscall! discard group.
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
