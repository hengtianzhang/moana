//! 在其余核已下线的配置里请求 PSCI powerdown，再确认 RTC 唤醒。

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::cap::SuspendMode;

#[moana_std::main]
fn main() {
    // SAFETY: 本例的单核配置独占 RTC、SPI 和根任务启动资源。
    unsafe {
        qsupport::suspend_with_rtc(
            SuspendMode::Deep,
            qruntime::first_free_slot(),
            |line| qruntime::println!("{line}"),
            qruntime::flush,
        );
    }
}
