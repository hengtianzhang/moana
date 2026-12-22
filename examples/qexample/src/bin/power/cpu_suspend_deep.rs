//! 演示用 `PowerControl` 请求 PSCI powerdown。
//!
//! 在支持深睡的单核配置上，PL031 闹钟唤醒 CPU 并交付通知。

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::cap::SuspendMode;
use qsupport::{Setup, boot_info};

#[moana_std::main]
fn main() {
    // SAFETY: 本例的单核配置独占 RTC、SPI 和根任务启动资源。
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        qsupport::suspend_with_rtc(
            SuspendMode::Deep,
            &mut setup,
            |line| qruntime::println!("{line}"),
            qruntime::flush,
        );
    }
}
