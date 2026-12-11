//! 在其余核已下线的配置里请求 PSCI powerdown，再确认 RTC 唤醒。

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::cap::SuspendMode;

#[moana_std::main]
fn main() {
    cpu_suspend::suspend_with_rtc(SuspendMode::Deep);
}
