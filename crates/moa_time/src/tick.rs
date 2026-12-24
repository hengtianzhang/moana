// SPDX-License-Identifier: Apache-2.0
//! Counter tick, nanosecond duration, and integer conversion.

use core::ops::{Add, AddAssign, Sub, SubAssign};

use moa_types::newtype;

use crate::NSEC_PER_SEC;

newtype! {
    /// A moment or duration expressed in ticks of a shared frequency counter.
    pub struct Tick(u64);
}

impl Tick {
    /// Zero tick.
    pub const ZERO: Self = Self::from(0);
    /// The maximum value that a counter type can represent.
    pub const MAX: Self = Self::from(u64::MAX);

    /// Add with saturation: if overflow occurs, return the maximum value.
    #[must_use]
    #[inline(always)]
    pub const fn saturating_add(self, rhs: Self) -> Self {
        Self::from(self.value().saturating_add(rhs.value()))
    }

    /// Subtract. If result is negative, take zero.
    #[must_use]
    #[inline(always)]
    pub const fn saturating_sub(self, rhs: Self) -> Self {
        Self::from(self.value().saturating_sub(rhs.value()))
    }

    /// Multiply by a dimensionless factor. If overflow occurs, take the maximum value.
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
    /// A duration in nanoseconds, occupying one 64-bit message word.
    ///
    /// Budgets, periods, CPU time and domain windows share this unit. Construction preserves
    /// the full value. Each interface checks its own range and minimum duration.
    ///
    /// The hardware timer frequency limits scheduling precision even though the ABI uses
    /// nanoseconds.
    pub struct TimeNs(u64);
}

/// Reduced ratio of ticks to nanoseconds. Callers with a fixed frequency can
/// construct it at compile time.
#[derive(Clone, Copy, Debug)]
pub struct TickRate {
    ticks: Tick,
    nanos: TimeNs,
}

impl TickRate {
    /// Derive the ratio from a counter frequency in Hz. A zero frequency returns `None`.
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

    /// Convert nanoseconds to ticks, rounding down. Return `None` on counter overflow.
    #[inline]
    pub const fn nanos_to_ticks_floor(&self, nanos: TimeNs) -> Option<Tick> {
        match scale(nanos.value(), self.ticks.value(), self.nanos.value(), false) {
            Some(ticks) => Some(Tick::from(ticks)),
            None => None,
        }
    }

    /// Convert nanoseconds to ticks, rounding up. Return `None` on counter overflow.
    #[inline]
    pub const fn nanos_to_ticks_ceil(&self, nanos: TimeNs) -> Option<Tick> {
        match scale(nanos.value(), self.ticks.value(), self.nanos.value(), true) {
            Some(ticks) => Some(Tick::from(ticks)),
            None => None,
        }
    }

    /// Convert ticks to nanoseconds, rounding down. Return `None` on 64-bit overflow.
    #[inline]
    pub const fn ticks_to_nanos_floor(&self, ticks: Tick) -> Option<TimeNs> {
        match scale(ticks.value(), self.nanos.value(), self.ticks.value(), false) {
            Some(nanos) => Some(TimeNs::from(nanos)),
            None => None,
        }
    }

    /// Convert ticks to nanoseconds, rounding up. Return `None` on 64-bit overflow.
    #[inline]
    pub const fn ticks_to_nanos_ceil(&self, ticks: Tick) -> Option<TimeNs> {
        match scale(ticks.value(), self.nanos.value(), self.ticks.value(), true) {
            Some(nanos) => Some(TimeNs::from(nanos)),
            None => None,
        }
    }

    /// Convert ticks to nanoseconds, rounding down and saturating at the maximum 64-bit value.
    #[inline]
    pub const fn saturating_ticks_to_nanos_floor(&self, ticks: Tick) -> TimeNs {
        match self.ticks_to_nanos_floor(ticks) {
            Some(nanos) => nanos,
            None => TimeNs::from(u64::MAX),
        }
    }

    /// Convert ticks to nanoseconds, rounding up and saturating at the maximum 64-bit value.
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
        // On overflow, extract the full group first. Since both multipliers can be represented in
        // u32, the product of remainders is guaranteed to fit.
        let Some(whole) = (value / denominator).checked_mul(numerator) else { return None };
        (whole, (value % denominator) * numerator)
    };
    let fraction = if ceil { remainder.div_ceil(denominator) } else { remainder / denominator };
    whole.checked_add(fraction)
}
