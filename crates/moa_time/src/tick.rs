// SPDX-License-Identifier: Apache-2.0
//! 计数器与纳秒之间的整数换算。

use moa_types::newtype;

use crate::NSEC_PER_SEC;

newtype! {
    /// 同一频率计数器的计数值，单位为 tick。
    pub struct Tick(u64);
}

/// 约分后的 tick 与纳秒之比。固定频率的调用者可以在编译期构造。
#[derive(Clone, Copy, Debug)]
pub struct TickRate {
    ticks: u64,
    nanos: u64,
}

impl TickRate {
    /// 从计数器频率（Hz）构造换算比例。频率为零时返回 `None`。
    pub const fn new(hz: u32) -> Option<Self> {
        if hz == 0 {
            return None;
        }
        let hz = hz as u64;
        let (mut a, mut b) = (hz, NSEC_PER_SEC);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        Some(Self { ticks: hz / a, nanos: NSEC_PER_SEC / a })
    }

    /// 纳秒换算为 tick，向下取整。结果超出计数范围时返回 `None`。
    #[inline]
    pub const fn nanos_to_ticks_floor(&self, nanos: u64) -> Option<Tick> {
        match scale(nanos, self.ticks, self.nanos, false) {
            Some(ticks) => Some(Tick::from(ticks)),
            None => None,
        }
    }

    /// 纳秒换算为 tick，向上取整。结果超出计数范围时返回 `None`。
    #[inline]
    pub const fn nanos_to_ticks_ceil(&self, nanos: u64) -> Option<Tick> {
        match scale(nanos, self.ticks, self.nanos, true) {
            Some(ticks) => Some(Tick::from(ticks)),
            None => None,
        }
    }

    /// tick 换算为纳秒，向下取整。结果超出 64 位时返回 `None`。
    #[inline]
    pub const fn ticks_to_nanos_floor(&self, ticks: Tick) -> Option<u64> {
        scale(ticks.value(), self.nanos, self.ticks, false)
    }

    /// tick 换算为纳秒，向上取整。结果超出 64 位时返回 `None`。
    #[inline]
    pub const fn ticks_to_nanos_ceil(&self, ticks: Tick) -> Option<u64> {
        scale(ticks.value(), self.nanos, self.ticks, true)
    }
}

#[inline]
const fn scale(value: u64, numerator: u64, denominator: u64, ceil: bool) -> Option<u64> {
    let (whole, remainder) = if let Some(product) = value.checked_mul(numerator) {
        (0, product)
    } else {
        // 乘积越界时，先拆出整组。两个倍率均能用 u32 表示，余数乘积一定容得下。
        let Some(whole) = (value / denominator).checked_mul(numerator) else { return None };
        (whole, (value % denominator) * numerator)
    };
    let fraction = if ceil { remainder.div_ceil(denominator) } else { remainder / denominator };
    whole.checked_add(fraction)
}
