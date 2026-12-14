// SPDX-License-Identifier: Apache-2.0
//! 时间类型、时间单位及硬件计数器 tick 的整数换算。
//!
//! 在常量表达式中调用泛型时间单位函数需要启用 `const_trait_impl`。

#![no_std]
#![feature(const_trait_impl)]

mod tick;
mod units;

pub use tick::{Tick, TickRate, TimeNs};
pub use units::{
    MSEC_PER_SEC, NSEC_PER_MSEC, NSEC_PER_SEC, NSEC_PER_USEC, SEC_PER_DAY, SEC_PER_HOUR,
    SEC_PER_MINUTE, TimeUint, USEC_PER_MSEC, USEC_PER_SEC, msec_to_nsec, msec_to_sec, msec_to_usec,
    nsec_to_msec, nsec_to_sec, nsec_to_usec, sec_to_msec, sec_to_nsec, sec_to_usec, usec_to_msec,
    usec_to_nsec, usec_to_sec,
};
