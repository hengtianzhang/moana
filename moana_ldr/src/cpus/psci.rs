//! 加载器的 PSCI 版本查询与起核调用。

use moa_boot::PsciConduit;

use crate::config::LoaderConfig;

const PSCI_VERSION: u32 = 0x8400_0000;
const PSCI_CPU_ON: u32 = 0xc400_0003;
const PSCI_0_2: u32 = 0x0000_0002;

/// 通过板型配置的调用通道查询 PSCI 固件，确认版本高于 0.2 后打印版本和通道。
pub(crate) fn psci_init<C: LoaderConfig>() {
    let conduit = C::PSCI_CONDUIT;
    let method = conduit.as_str();
    // SAFETY: 使用板型指定的固件通道，PSCI_VERSION 只查询版本，所有参数均为零。
    let status = unsafe { call(conduit, PSCI_VERSION, 0, 0, 0) };
    let version = u32::try_from(status)
        .unwrap_or_else(|_| panic!("PSCI_VERSION via {method} failed: {status}"));
    let major = version >> 16;
    let minor = version & u32::from(u16::MAX);
    assert!(
        version > PSCI_0_2,
        "PSCI {major}.{minor} via {method} is unsupported, expected a version greater than 0.2"
    );
    println!("PSCI firmware: version={major}.{minor}, conduit={method}");
}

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
    // SAFETY: 调用方保证 PSCI 通道、目标核、入口和上下文有效。
    unsafe { call(conduit, PSCI_CPU_ON, affinity, entry, context) }
}

/// # Safety
/// 调用通道以及功能号和参数须符合固件约定。
#[inline]
unsafe fn call(conduit: PsciConduit, function: u32, arg1: u64, arg2: usize, arg3: usize) -> i32 {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::arch::asm;

            let status: i32;

            macro_rules! invoke {
                ($instruction:literal) => {
                    asm!(
                        $instruction,
                        inlateout("x0") function.cast_signed() => status,
                        inlateout("x1") arg1 => _,
                        inlateout("x2") arg2 => _,
                        inlateout("x3") arg3 => _,
                        inlateout("x4") 0usize => _,
                        inlateout("x5") 0usize => _,
                        inlateout("x6") 0usize => _,
                        inlateout("x7") 0usize => _,
                        clobber_abi("C"),
                        options(nostack),
                    )
                };
            }

            // SAFETY: 调用方保证功能号、调用通道及参数有效。
            unsafe {
                if function == PSCI_CPU_ON {
                    // 固件拉起目标核前，完成主核对共享启动状态的写入。
                    asm!("dsb sy", options(nostack, preserves_flags));
                }
                match conduit {
                    PsciConduit::Smc => invoke!("smc #0"),
                    PsciConduit::Hvc => invoke!("hvc #0"),
                }
            }
            status
        }
        _ => {
            let _ = (conduit, function, arg1, arg2, arg3);
            unreachable!("PSCI calls require an AArch64 bare-metal softfloat target");
        }
    }
}
