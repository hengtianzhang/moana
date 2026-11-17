//! Panic 入口及可由用户属性宏覆盖的默认处理。

#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = ""))]
use core::arch::asm;
use core::cfg_select;
use core::panic::PanicInfo;

unsafe extern "Rust" {
    fn __moana_user_panic(info: &PanicInfo<'_>) -> !;
}

/// 将 panic 信息交给用户处理函数，未定义时使用下方默认弱符号。
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "", not(test)))]
#[panic_handler]
fn panic_handler(info: &PanicInfo<'_>) -> ! {
    // SAFETY: 属性宏生成的强符号和默认弱符号均遵循此 Rust ABI，并接受有效借用。
    unsafe { __moana_user_panic(info) }
}

/// 默认通过软件断点产生用户故障，不依赖 TLS、IPC 或分配器。
/// 故障处理者恢复执行后再次触发，不在 panic 处理内部递归发起 panic。
#[linkage = "weak"]
#[unsafe(export_name = "__moana_user_panic")]
fn default_panic(_info: &PanicInfo<'_>) -> ! {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            loop {
                // SAFETY: BRK 在用户态产生同步异常，不直接访问内存。
                unsafe { asm!("brk #0", options(nostack)) };
            }
        }
        _ => { unreachable!() }
    }
}
