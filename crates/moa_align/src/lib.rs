//! 2 的幂对齐与取整原语
//!
//! 集中提供全仓使用的 [`align_up`]、[`checked_align_up`]、[`align_down`]、[`is_aligned`]、
//! [`ceil_log2`]。所有函数对实现了 [`Uint`] 的无符号整数泛型，且均为 `const fn`。
//! 对齐函数用位掩码实现，`align` 为运行时值时也不引入除法。
//!
//! # 前置条件
//!
//! 对齐函数的 `align` 必须是非零的 2 的幂，且与 `value` 同类型。
//! 该条件只在启用 `debug_assertions` 时检查；未启用时不检查，违反条件不会引发未定义行为，
//! 但结果没有意义。来自外部输入的 `align` 须由调用方先校验。

#![no_std]
#![feature(const_trait_impl)]

/// 可用于本 crate 原语的无符号整数类型。
///
/// 已为全部无符号原生整数实现；该 trait 已封闭，外部不能实现，也不能调用其内部方法。
pub const trait Uint: [const] sealed::Sealed {}

mod sealed {
    /// 各原语的按类型实现；位于私有模块，外部无法命名与调用。
    pub const trait Sealed: Copy {
        /// 见 [`crate::align_up`]。
        fn align_up(self, align: Self) -> Self;
        /// 见 [`crate::checked_align_up`]。
        fn checked_align_up(self, align: Self) -> Option<Self>;
        /// 见 [`crate::align_down`]。
        fn align_down(self, align: Self) -> Self;
        /// 见 [`crate::is_aligned`]。
        fn is_aligned(self, align: Self) -> bool;
        /// 见 [`crate::ceil_log2`]。
        fn ceil_log2(self) -> u32;
    }
}

macro_rules! impl_uint {
    ($($ty:ty),* $(,)?) => {$(
        impl const sealed::Sealed for $ty {
            #[inline(always)]
            fn align_up(self, align: Self) -> Self {
                debug_assert!(align.is_power_of_two());
                (self + (align - 1)) & !(align - 1)
            }

            #[inline(always)]
            fn checked_align_up(self, align: Self) -> Option<Self> {
                debug_assert!(align.is_power_of_two());
                match self.checked_add(align - 1) {
                    Some(sum) => Some(sum & !(align - 1)),
                    None => None,
                }
            }

            #[inline(always)]
            fn align_down(self, align: Self) -> Self {
                debug_assert!(align.is_power_of_two());
                self & !(align - 1)
            }

            #[inline(always)]
            fn is_aligned(self, align: Self) -> bool {
                debug_assert!(align.is_power_of_two());
                self & (align - 1) == 0
            }

            #[inline(always)]
            fn ceil_log2(self) -> u32 {
                // `n - 1` 的有效位数即 `⌈log₂ n⌉`；饱和减法让 0 与 1 同归 0，无需分支。
                <$ty>::BITS - self.saturating_sub(1).leading_zeros()
            }
        }

        impl const Uint for $ty {}
    )*};
}

impl_uint!(u8, u16, u32, u64, u128, usize);

/// 把 `value` 向上对齐到 `align` 的倍数。
///
/// `align` 须为非零的 2 的幂，且 `value + (align - 1)` 不得超出 `T` 的范围。
/// 超出时，启用溢出检查的构建会 panic，未启用时回绕成错误的小值；
/// `value` 可能接近 `T::MAX` 时应改用 [`checked_align_up`]。
#[must_use]
#[inline(always)]
pub const fn align_up<T: [const] Uint>(value: T, align: T) -> T {
    T::align_up(value, align)
}

/// 把 `value` 向上对齐到 `align` 的倍数；结果无法用 `T` 表示时返回 `None`。
///
/// `align` 须为非零的 2 的幂。
#[must_use]
#[inline(always)]
pub const fn checked_align_up<T: [const] Uint>(value: T, align: T) -> Option<T> {
    T::checked_align_up(value, align)
}

/// 把 `value` 向下对齐到 `align` 的倍数。结果不大于 `value`，总能表示，因此没有 checked 版本。
///
/// `align` 须为非零的 2 的幂。
#[must_use]
#[inline(always)]
pub const fn align_down<T: [const] Uint>(value: T, align: T) -> T {
    T::align_down(value, align)
}

/// `value` 是否为 `align` 的倍数。
///
/// `align` 须为非零的 2 的幂。计数整除或除数不是 2 的幂时，应使用 `is_multiple_of`。
#[must_use]
#[inline(always)]
pub const fn is_aligned<T: [const] Uint>(value: T, align: T) -> bool {
    T::is_aligned(value, align)
}

/// 向上取整的以 2 为底对数：返回满足 `(1 << k) >= n` 的最小 `k`，即 `⌈log₂ n⌉`。
///
/// 约定 `n == 0` 与 `n == 1` 均返回 `0`。`n` 大于 `T` 最高位的值时返回 `T::BITS`，
/// 此时 `1 << k` 会溢出，调用方须先与自身上限比较再移位。buddy 分配以页数为 `n` 求块阶。
#[must_use]
#[inline(always)]
pub const fn ceil_log2<T: [const] Uint>(n: T) -> u32 {
    T::ceil_log2(n)
}
