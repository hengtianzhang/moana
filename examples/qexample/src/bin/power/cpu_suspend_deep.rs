//! Request PSCI powerdown with `PowerControl`.
//!
//! On a single-core configuration with deep sleep, the PL031 timer wakes up the CPU
//! and delivers a notification.

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::cap::SuspendMode;
use qsupport::{Setup, boot_info};

#[moana_std::main]
fn main() {
    // SAFETY: This example's single-core configuration exclusively occupies RTC, SPI, and root task
    // startup resources.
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
