// SPDX-License-Identifier: Apache-2.0
//! Time unit constants and conversions between ns, us, ms, s

/// Number of milliseconds in a second
pub const MSEC_PER_SEC: u64 = 1_000;
/// Number of microseconds in one millisecond
pub const USEC_PER_MSEC: u64 = 1_000;
/// Number of nanoseconds in one microsecond
pub const NSEC_PER_USEC: u64 = 1_000;
/// Number of nanoseconds in one millisecond
pub const NSEC_PER_MSEC: u64 = 1_000_000;
/// Number of microseconds in a second
pub const USEC_PER_SEC: u64 = 1_000_000;
/// Number of nanoseconds in a second
pub const NSEC_PER_SEC: u64 = 1_000_000_000;

/// Number of seconds in a day (for UTC calendar conversion).
pub const SEC_PER_DAY: u64 = 86_400;
/// Number of seconds in an hour.
pub const SEC_PER_HOUR: u64 = 3_600;
/// Number of seconds in a minute.
pub const SEC_PER_MINUTE: u64 = 60;

/// An unsigned integer type usable for time unit conversion.
///
/// Implemented for `u32`, `u64`, `u128`, and `usize`. All can hold [`NSEC_PER_SEC`]. A narrower
/// type cannot represent the ratio between seconds and nanoseconds. The trait is now closed.
pub const trait TimeUint: [const] sealed::Sealed {}

mod sealed {
    /// Conversion requires type-specific implementations. Located in a private module, not nameable
    /// or callable from outside.
    pub const trait Sealed: Copy {
        /// Ratio between adjacent units (s, ms, us, ns) is 10^3.
        const THOUSAND: Self;

        /// Scaling factor across two-level units of 10^6.
        const MILLION: Self;

        /// Conversion rate between seconds and nanoseconds is 10^9.
        const BILLION: Self;

        /// Convert to finer units: saturated multiplication.
        fn finer(self, factor: Self) -> Self;

        /// Convert to a coarser unit: floor division.
        fn coarser(self, factor: Self) -> Self;
    }
}

macro_rules! impl_time_uint {
    ($($ty:ty),* $(,)?) => {$(
        const impl sealed::Sealed for $ty {
            const THOUSAND: Self = 1_000;
            const MILLION: Self = 1_000_000;
            const BILLION: Self = 1_000_000_000;

            #[inline(always)]
            fn finer(self, factor: Self) -> Self {
                self.saturating_mul(factor)
            }

            #[inline(always)]
            fn coarser(self, factor: Self) -> Self {
                self / factor
            }
        }

        const impl TimeUint for $ty {}
    )*};
}

impl_time_uint!(u32, u64, u128, usize);

// Conversion convention: when converting to a coarser unit, round down. When converting to a finer
// unit, if the result exceeds `T`, saturate to `T::MAX`.
// Timeout, delay, etc. durations are saturated rather than wrapping to very short values. The cost
// is only a single overflow check.

/// Convert nanoseconds to microseconds, rounding down.
#[must_use]
#[inline(always)]
pub const fn nsec_to_usec<T: [const] TimeUint>(ns: T) -> T {
    T::coarser(ns, T::THOUSAND)
}

/// Convert nanoseconds to milliseconds, rounding down.
#[must_use]
#[inline(always)]
pub const fn nsec_to_msec<T: [const] TimeUint>(ns: T) -> T {
    T::coarser(ns, T::MILLION)
}

/// Convert nanoseconds to seconds, rounding down.
#[must_use]
#[inline(always)]
pub const fn nsec_to_sec<T: [const] TimeUint>(ns: T) -> T {
    T::coarser(ns, T::BILLION)
}

/// Convert microseconds to nanoseconds, saturating at `T::MAX` on overflow.
#[must_use]
#[inline(always)]
pub const fn usec_to_nsec<T: [const] TimeUint>(us: T) -> T {
    T::finer(us, T::THOUSAND)
}

/// Convert microseconds to milliseconds, rounding down.
#[must_use]
#[inline(always)]
pub const fn usec_to_msec<T: [const] TimeUint>(us: T) -> T {
    T::coarser(us, T::THOUSAND)
}

/// Convert microseconds to seconds, rounding down.
#[must_use]
#[inline(always)]
pub const fn usec_to_sec<T: [const] TimeUint>(us: T) -> T {
    T::coarser(us, T::MILLION)
}

/// Convert milliseconds to nanoseconds, saturating at `T::MAX` on overflow.
#[must_use]
#[inline(always)]
pub const fn msec_to_nsec<T: [const] TimeUint>(ms: T) -> T {
    T::finer(ms, T::MILLION)
}

/// Convert milliseconds to microseconds, saturating at `T::MAX` on overflow.
#[must_use]
#[inline(always)]
pub const fn msec_to_usec<T: [const] TimeUint>(ms: T) -> T {
    T::finer(ms, T::THOUSAND)
}

/// Convert milliseconds to seconds, rounding down.
#[must_use]
#[inline(always)]
pub const fn msec_to_sec<T: [const] TimeUint>(ms: T) -> T {
    T::coarser(ms, T::THOUSAND)
}

/// Convert seconds to nanoseconds, saturating at `T::MAX` on overflow.
#[must_use]
#[inline(always)]
pub const fn sec_to_nsec<T: [const] TimeUint>(s: T) -> T {
    T::finer(s, T::BILLION)
}

/// Convert seconds to microseconds, saturating at `T::MAX` on overflow.
#[must_use]
#[inline(always)]
pub const fn sec_to_usec<T: [const] TimeUint>(s: T) -> T {
    T::finer(s, T::MILLION)
}

/// Convert seconds to milliseconds, saturating at `T::MAX` on overflow.
#[must_use]
#[inline(always)]
pub const fn sec_to_msec<T: [const] TimeUint>(s: T) -> T {
    T::finer(s, T::THOUSAND)
}
