//! 加载器启动阶段的虚拟计数器。

/// 读取本核虚拟计数器的当前计数值。
pub(crate) fn tick() -> u64 {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            let value: u64;
            // SAFETY: 加载器在 EL1 运行，入口和固件允许读取虚拟计数器。
            unsafe {
                core::arch::asm!(
                    "mrs {value}, cntvct_el0",
                    value = out(reg) value,
                    options(nomem, nostack, preserves_flags),
                );
            }
            value
        }
        _ => unreachable!("the loader counter requires an AArch64 bare-metal softfloat target"),
    }
}
