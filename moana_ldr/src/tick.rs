//! 加载器启动阶段的虚拟计数器。

const NANOS_PER_SECOND: u64 = 1_000_000_000;

/// 校验板型频率与 `CNTFRQ_EL0` 一致，并输出计数周期。
pub(crate) fn validate_frequency(configured: u64) {
    let frequency = counter_frequency();
    assert_ne!(frequency, 0, "CNTFRQ_EL0 reports a zero counter frequency");
    assert_eq!(configured, frequency, "configured counter frequency differs from CNTFRQ_EL0");

    let period = (NANOS_PER_SECOND * 1_000 + frequency / 2) / frequency;
    let nanos = period / 1_000;
    let fraction = period % 1_000;
    if fraction == 0 {
        println!("System counter: {frequency} Hz, {nanos} ns/tick");
    } else {
        println!("System counter: {frequency} Hz, {nanos}.{fraction:03} ns/tick");
    }
}

fn counter_frequency() -> u64 {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            let value: u64;
            // SAFETY: 加载器在 EL1 运行，入口和固件允许读取系统计数器频率。
            unsafe {
                core::arch::asm!(
                    "mrs {value}, cntfrq_el0",
                    value = out(reg) value,
                    options(nomem, nostack, preserves_flags),
                );
            }
            value
        }
        _ => unreachable!("the loader counter requires an AArch64 bare-metal softfloat target"),
    }
}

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
