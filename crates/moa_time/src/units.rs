// SPDX-License-Identifier: Apache-2.0
//! 时间单位常量与 ns/us/ms/s 换算

use moa_types::newtype;

newtype! {
    /// 以纳秒为单位的时长，占一个 64 位消息字。
    ///
    /// 调度预算、周期、已消耗时间和调度域时长统一使用此单位。
    /// 构造时保留完整数值，范围和最小可用时长由相应接口检查。
    /// 纳秒是接口单位，实际计时与调度精度仍受硬件计时器频率限制。
    pub struct TimeNs(u64);
}

/// 一秒包含的毫秒数
pub const MSEC_PER_SEC: u64 = 1_000;
/// 一毫秒包含的微秒数
pub const USEC_PER_MSEC: u64 = 1_000;
/// 一微秒包含的纳秒数
pub const NSEC_PER_USEC: u64 = 1_000;
/// 一毫秒包含的纳秒数
pub const NSEC_PER_MSEC: u64 = 1_000_000;
/// 一秒包含的微秒数
pub const USEC_PER_SEC: u64 = 1_000_000;
/// 一秒包含的纳秒数
pub const NSEC_PER_SEC: u64 = 1_000_000_000;
/// 一天包含的秒数（UTC 历法换算用）。
pub const SEC_PER_DAY: u64 = 86_400;
/// 一小时包含的秒数。
pub const SEC_PER_HOUR: u64 = 3_600;
/// 一分钟包含的秒数。
pub const SEC_PER_MINUTE: u64 = 60;

/// 可用于时间单位换算的无符号整数类型。
///
/// 已为 `u32`、`u64`、`u128` 与 `usize` 实现，它们都能容纳 [`NSEC_PER_SEC`]。
/// 更窄的类型无法表示秒与纳秒之间的倍率。该 trait 已封闭。
pub const trait TimeUint: [const] sealed::Sealed {}

mod sealed {
    /// 换算所需的按类型实现；位于私有模块，外部无法命名与调用。
    pub const trait Sealed: Copy {
        /// 相邻单位（s、ms、us、ns）之间的倍率 10^3。
        const THOUSAND: Self;
        /// 跨两级单位的倍率 10^6。
        const MILLION: Self;
        /// 秒与纳秒之间的倍率 10^9。
        const BILLION: Self;

        /// 换算到更细单位：饱和乘法。
        fn finer(self, factor: Self) -> Self;

        /// 换算到更粗单位：向下取整的除法。
        fn coarser(self, factor: Self) -> Self;
    }
}

macro_rules! impl_time_uint {
    ($($ty:ty),* $(,)?) => {$(
        impl const sealed::Sealed for $ty {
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

        impl const TimeUint for $ty {}
    )*};
}

impl_time_uint!(u32, u64, u128, usize);

// 换算约定：换到更粗单位时向下取整；换到更细单位时结果超出 `T` 则饱和为 `T::MAX`。
// 超时、延时等时长按饱和处理不会回绕成极短的值，代价只是一次溢出判断。

/// 纳秒 → 微秒，向下取整。
#[must_use]
#[inline(always)]
pub const fn nsec_to_usec<T: [const] TimeUint>(ns: T) -> T {
    T::coarser(ns, T::THOUSAND)
}

/// 纳秒 → 毫秒，向下取整。
#[must_use]
#[inline(always)]
pub const fn nsec_to_msec<T: [const] TimeUint>(ns: T) -> T {
    T::coarser(ns, T::MILLION)
}

/// 纳秒 → 秒，向下取整。
#[must_use]
#[inline(always)]
pub const fn nsec_to_sec<T: [const] TimeUint>(ns: T) -> T {
    T::coarser(ns, T::BILLION)
}

/// 微秒 → 纳秒，超出 `T` 时饱和为 `T::MAX`。
#[must_use]
#[inline(always)]
pub const fn usec_to_nsec<T: [const] TimeUint>(us: T) -> T {
    T::finer(us, T::THOUSAND)
}

/// 微秒 → 毫秒，向下取整。
#[must_use]
#[inline(always)]
pub const fn usec_to_msec<T: [const] TimeUint>(us: T) -> T {
    T::coarser(us, T::THOUSAND)
}

/// 微秒 → 秒，向下取整。
#[must_use]
#[inline(always)]
pub const fn usec_to_sec<T: [const] TimeUint>(us: T) -> T {
    T::coarser(us, T::MILLION)
}

/// 毫秒 → 纳秒，超出 `T` 时饱和为 `T::MAX`。
#[must_use]
#[inline(always)]
pub const fn msec_to_nsec<T: [const] TimeUint>(ms: T) -> T {
    T::finer(ms, T::MILLION)
}

/// 毫秒 → 微秒，超出 `T` 时饱和为 `T::MAX`。
#[must_use]
#[inline(always)]
pub const fn msec_to_usec<T: [const] TimeUint>(ms: T) -> T {
    T::finer(ms, T::THOUSAND)
}

/// 毫秒 → 秒，向下取整。
#[must_use]
#[inline(always)]
pub const fn msec_to_sec<T: [const] TimeUint>(ms: T) -> T {
    T::coarser(ms, T::THOUSAND)
}

/// 秒 → 纳秒，超出 `T` 时饱和为 `T::MAX`。
#[must_use]
#[inline(always)]
pub const fn sec_to_nsec<T: [const] TimeUint>(s: T) -> T {
    T::finer(s, T::BILLION)
}

/// 秒 → 微秒，超出 `T` 时饱和为 `T::MAX`。
#[must_use]
#[inline(always)]
pub const fn sec_to_usec<T: [const] TimeUint>(s: T) -> T {
    T::finer(s, T::MILLION)
}

/// 秒 → 毫秒，超出 `T` 时饱和为 `T::MAX`。
#[must_use]
#[inline(always)]
pub const fn sec_to_msec<T: [const] TimeUint>(s: T) -> T {
    T::finer(s, T::THOUSAND)
}
