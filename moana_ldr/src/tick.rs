//! 加载器启动阶段的虚拟计数器。

use moa_boot::validate_counter_frequency;
use moa_time::{NSEC_PER_SEC, counter_frequency};

use crate::config::LoaderConfig;

/// 校验板型频率与 `CNTFRQ_EL0` 一致，并输出计数周期。
pub(crate) fn tick_init<C: LoaderConfig>() {
    let frequency = C::COUNTER_FREQUENCY_HZ;
    let actual = counter_frequency();
    assert!(
        validate_counter_frequency::<C>(actual).is_ok(),
        "configured counter frequency {frequency} differs from CNTFRQ_EL0 {actual}"
    );

    let frequency = u64::from(frequency);
    let period = (NSEC_PER_SEC * 1_000 + frequency / 2) / frequency;
    let nanos = period / 1_000;
    let fraction = period % 1_000;
    if fraction == 0 {
        println!("System counter: {frequency} Hz, {nanos} ns/tick");
    } else {
        println!("System counter: {frequency} Hz, {nanos}.{fraction:03} ns/tick");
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
        },
        _ => unreachable!("the loader counter requires an AArch64 bare-metal softfloat target"),
    }
}
