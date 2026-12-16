//! Panic 入口及可由用户属性宏覆盖的默认处理。

use core::cfg_select;
use core::panic::PanicInfo;

unsafe extern "Rust" {
    fn __moana_user_panic(info: &PanicInfo<'_>) -> !;
}

/// 将 panic 信息交给用户处理函数，未定义时使用下方默认弱符号。
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "", not(test)))]
#[cold]
#[panic_handler]
fn panic_handler(info: &PanicInfo<'_>) -> ! {
    // SAFETY: 属性宏生成的强符号和默认弱符号均遵循此 Rust ABI，并接受有效借用。
    unsafe { __moana_user_panic(info) }
}

/// 跳转到虚拟地址 `0x0de0`。零页未映射时，内核报告取指故障。
/// 使用默认处理时，用户地址空间须保留零页不映射。
#[cold]
#[linkage = "weak"]
#[unsafe(export_name = "__moana_user_panic")]
fn default_panic(_: &PanicInfo<'_>) -> ! {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            // SAFETY: 目标地址未映射，跳转将产生取指故障，控制流不会返回此处。
            unsafe {
                core::arch::asm!(
                    "mov x16, #0x0de0",
                    "br x16",
                    moa_barrier::sls_barrier_asm!(),
                    options(noreturn, nostack),
                )
            }
        }
        _ => { unreachable!() }
    }
}
