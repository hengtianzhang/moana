//! 从用户态读取 `AArch64` 的虚拟计数器。

use moana_std::moa::time::{Tick, TickRate};

/// 读取虚拟计数器。
pub fn counter() -> Tick {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            let value: u64;
            // SAFETY: Moana 允许用户态读取虚拟计数器。
            unsafe {
                core::arch::asm!("mrs {value}, cntvct_el0", value = out(reg) value,
                    options(nostack, preserves_flags));
            }
            Tick::from(value)
        }
        _ => { unreachable!() }
    }
}

/// 读取计数器频率并构造换算比例。
///
/// # Panics
/// 计数器频率为零时触发。
pub fn tick_rate() -> TickRate {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            let hz: u32;
            // SAFETY: AArch64 允许 EL0 读取计数器频率。
            unsafe {
                core::arch::asm!("mrs {hz:x}, cntfrq_el0", hz = out(reg) hz,
                    options(nomem, nostack, preserves_flags));
            }
            TickRate::new(hz).expect("counter frequency")
        }
        _ => { unreachable!() }
    }
}
