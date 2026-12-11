//! 从 PSCI standby 调用返回，读取 RTC 唤醒通知。

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::cap::SuspendMode;

#[moana_std::main]
fn main() {
    cpu_suspend::suspend_with_rtc(SuspendMode::Light);
}
