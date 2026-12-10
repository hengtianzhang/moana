// SPDX-License-Identifier: Apache-2.0
//! 计数器 tick、纳秒时长及其整数换算。

use core::ops::{Add, AddAssign, Sub, SubAssign};

use moa_types::newtype;

use crate::NSEC_PER_SEC;

newtype! {
    /// 以同一频率计数器的 tick 表示的时刻或时长。
    pub struct Tick(u64);
}

impl Tick {
    /// 零 tick。
    pub const ZERO: Self = Self::from(0);
    /// 计数器类型能表示的最大值。
    pub const MAX: Self = Self::from(u64::MAX);

    /// 相加，超过计数范围时取最大值。
    #[must_use]
    #[inline(always)]
    pub const fn saturating_add(self, rhs: Self) -> Self {
        Self::from(self.value().saturating_add(rhs.value()))
    }

    /// 相减，结果为负时取零。
    #[must_use]
    #[inline(always)]
    pub const fn saturating_sub(self, rhs: Self) -> Self {
        Self::from(self.value().saturating_sub(rhs.value()))
    }

    /// 乘以无单位的倍数，超过计数范围时取最大值。
    #[must_use]
    #[inline(always)]
    pub const fn saturating_mul(self, factor: u64) -> Self {
        Self::from(self.value().saturating_mul(factor))
    }
}

impl Add for Tick {
    type Output = Self;

    #[inline(always)]
    fn add(self, rhs: Self) -> Self {
        Self::from(self.value() + rhs.value())
    }
}

impl AddAssign for Tick {
    #[inline(always)]
    fn add_assign(&mut self, rhs: Self) {
        *self = *self + rhs;
    }
}

impl Sub for Tick {
    type Output = Self;

    #[inline(always)]
    fn sub(self, rhs: Self) -> Self {
        Self::from(self.value() - rhs.value())
    }
}

impl SubAssign for Tick {
    #[inline(always)]
    fn sub_assign(&mut self, rhs: Self) {
        *self = *self - rhs;
    }
}

newtype! {
    /// 以纳秒为单位的时长，占一个 64 位消息字。
    ///
    /// 调度预算、周期、已消耗时间和调度域时长统一使用此单位。
    /// 构造时保留完整数值，范围和最小可用时长由相应接口检查。
    /// 纳秒是接口单位，实际计时与调度精度仍受硬件计时器频率限制。
    pub struct TimeNs(u64);
}

/// 约分后的 tick 与纳秒之比。固定频率的调用者可以在编译期构造。
#[derive(Clone, Copy, Debug)]
pub struct TickRate {
    ticks: Tick,
    nanos: TimeNs,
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
        Some(Self { ticks: Tick::from(hz / a), nanos: TimeNs::from(NSEC_PER_SEC / a) })
    }

    /// 纳秒换算为 tick，向下取整。结果超出计数范围时返回 `None`。
    #[inline]
    pub const fn nanos_to_ticks_floor(&self, nanos: TimeNs) -> Option<Tick> {
        match scale(nanos.value(), self.ticks.value(), self.nanos.value(), false) {
            Some(ticks) => Some(Tick::from(ticks)),
            None => None,
        }
    }

    /// 纳秒换算为 tick，向上取整。结果超出计数范围时返回 `None`。
    #[inline]
    pub const fn nanos_to_ticks_ceil(&self, nanos: TimeNs) -> Option<Tick> {
        match scale(nanos.value(), self.ticks.value(), self.nanos.value(), true) {
            Some(ticks) => Some(Tick::from(ticks)),
            None => None,
        }
    }

    /// tick 换算为纳秒，向下取整。结果超出 64 位时返回 `None`。
    #[inline]
    pub const fn ticks_to_nanos_floor(&self, ticks: Tick) -> Option<TimeNs> {
        match scale(ticks.value(), self.nanos.value(), self.ticks.value(), false) {
            Some(nanos) => Some(TimeNs::from(nanos)),
            None => None,
        }
    }

    /// tick 换算为纳秒，向上取整。结果超出 64 位时返回 `None`。
    #[inline]
    pub const fn ticks_to_nanos_ceil(&self, ticks: Tick) -> Option<TimeNs> {
        match scale(ticks.value(), self.nanos.value(), self.ticks.value(), true) {
            Some(nanos) => Some(TimeNs::from(nanos)),
            None => None,
        }
    }

    /// tick 换算为纳秒，向下取整。结果超出 64 位时返回 64 位最大值。
    #[inline]
    pub const fn saturating_ticks_to_nanos_floor(&self, ticks: Tick) -> TimeNs {
        match self.ticks_to_nanos_floor(ticks) {
            Some(nanos) => nanos,
            None => TimeNs::from(u64::MAX),
        }
    }

    /// tick 换算为纳秒，向上取整。结果超出 64 位时返回 64 位最大值。
    #[inline]
    pub const fn saturating_ticks_to_nanos_ceil(&self, ticks: Tick) -> TimeNs {
        match self.ticks_to_nanos_ceil(ticks) {
            Some(nanos) => nanos,
            None => TimeNs::from(u64::MAX),
        }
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
