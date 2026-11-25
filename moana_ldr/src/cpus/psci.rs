//! 加载器的 PSCI 起核调用。

use moa_boot::PsciConduit;

/// 调用 `PSCI CPU_ON` 启动指定核，返回固件状态码，零表示请求成功。
///
/// # Safety
/// 固件须支持所选调用通道。目标核须处于关闭状态，且入口物理地址须符合 PSCI 约定。
/// 启动方须已准备好共享内存和 `context` 所引用的资源，目标核进入时须参与缓存一致性。
pub(super) unsafe fn cpu_on(
    conduit: PsciConduit,
    affinity: u64,
    entry: usize,
    context: usize,
) -> i32 {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::arch::asm;

            const PSCI_CPU_ON: i32 = 0xc400_0003_u32.cast_signed();
            let status: i32;

            macro_rules! invoke {
                ($instruction:literal) => {
                    asm!(
                        // 固件拉起目标核前，完成主核对共享启动状态的写入。
                        "dsb sy",
                        $instruction,
                        inlateout("x0") PSCI_CPU_ON => status,
                        inlateout("x1") affinity => _,
                        inlateout("x2") entry => _,
                        inlateout("x3") context => _,
                        inlateout("x4") 0usize => _,
                        inlateout("x5") 0usize => _,
                        inlateout("x6") 0usize => _,
                        inlateout("x7") 0usize => _,
                        clobber_abi("C"),
                        options(nostack),
                    )
                };
            }

            // SAFETY: 调用方保证 PSCI 通道、目标核、入口和上下文有效。
            unsafe {
                match conduit {
                    PsciConduit::Smc => invoke!("smc #0"),
                    PsciConduit::Hvc => invoke!("hvc #0"),
                }
            }
            status
        }
        _ => {
            let _ = (conduit, affinity, entry, context);
            unreachable!("PSCI CPU_ON requires an AArch64 bare-metal softfloat target");
        }
    }
}
