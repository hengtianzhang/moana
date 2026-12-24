//! `AArch64` system call primitive. Input, output, and discard results are declared separately.

/// Execute a system call, fill in the number, three register groups, and
/// return expression in order.
///
/// - Write the number to `x8`, for example `Syscall::Call.value()`.
/// - Use `"register" => value` in the input group to specify the values to write before the call.
/// - Use `"register" => variable` in the output group to store return values in `u64` variables.
/// - Discarding group list in the kernel may also modify registers, and the compiler will treat
///   them as clobbered.
/// - The expression on the right of the last `=>` is the macro's return expression, evaluated after
///   returning from `svc #0`.
///
/// When the same register is used for both passing parameters and returning values, it is written
/// once in the input group and once in the output group.
/// Empty group is written as `[]`. The following `Call` sends an MR and retains only the MR0 reply.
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
/// The caller must supply all inputs required by the UAPI, declare every register the kernel may
/// modify, and meet the call's capability and user memory safety requirements.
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
                // SAFETY: The stub uses the registers specified by the UAPI. The caller satisfies
                // the preconditions for kernel memory access. Retain the default memory effects so
                // the compiler cannot move IPC buffer accesses across the SVC.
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
