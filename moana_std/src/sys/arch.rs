//! `AArch64` 系统调用原语。输入、输出和丢弃的结果分别声明。

/// 执行一次系统调用，按顺序填写编号、三组寄存器和返回表达式。
///
/// - 编号写入 `x8`，例如 `Syscall::Call.value()`。
/// - 输入组用 `"寄存器" => 值` 指定调用前写入的值。
/// - 输出组用 `"寄存器" => 变量` 接收返回值，变量类型为 `u64`。
/// - 丢弃组列出内核也可能改写的寄存器，编译器会将它们视为被覆盖。
/// - 最后一个 `=>` 右侧是宏的返回表达式，在 `svc #0` 返回后求值。
///
/// 同一寄存器既传参又返回时，在输入组和输出组各写一次。
/// 空组写作 `[]`。下面的 `Call` 发送一个 MR，并只保留回复的 MR0。
///
/// ```text
/// syscall!(
///     Syscall::Call.value(),
///     ["x0" => dest.value(), "x1" => info.value(), "x2" => mr0],
///     ["x0" => badge, "x1" => reply_info, "x2" => reply_mr0],
///     ["x3", "x4", "x5"] => (
///         Badge::from(badge), MessageInfo::from(reply_info), reply_mr0,
///     )
/// )
/// ```
///
/// 调用方须按 UAPI 提供所需输入，声明全部可能被内核改写的寄存器，
/// 并满足该调用对能力和用户内存的安全要求。
macro_rules! syscall {
    (
        $nr:expr,
        [$($input_reg:tt => $input:expr),* $(,)?],
        [$($output_reg:tt => $output:ident),* $(,)?],
        [$($discard:tt),* $(,)?]
        => $result:expr
    ) => {
        core::cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "") => {{
                $(let $output: u64;)*
                // SAFETY: 调用桩按 UAPI 声明寄存器，调用者保证内核访问内存的条件。
                // 保留默认内存影响，防止编译器把 IPC buffer 访问移过 SVC。
                unsafe {
                    core::arch::asm!(
                        "svc #0",
                        $(in($input_reg) $input,)*
                        $(lateout($output_reg) $output,)*
                        $(lateout($discard) _,)*
                        in("x8") $nr,
                        options(nostack),
                    );
                }
                $result
            }}
            _ => {{
                let _ = ($nr, $($input,)*);
                unreachable!()
            }}
        }
    };
}

pub(crate) use syscall;
