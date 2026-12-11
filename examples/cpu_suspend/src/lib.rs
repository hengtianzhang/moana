//! 为浅睡和深睡示例设置 PL031 唤醒中断。

#![no_std]

mod rtc;

pub use rtc::suspend_with_rtc;
