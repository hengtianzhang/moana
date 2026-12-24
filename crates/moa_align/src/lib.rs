//! Power-of-two alignment and integer logarithms.
//!
//! All operations are constant functions over unsigned integers implementing [`Uint`]. Alignment
//! uses bit masks even when the alignment is known only at runtime.
//!
//! # Preconditions
//!
//! Pass a nonzero power of two for `align`, of the same type as `value`. The functions assume this
//! property. Check external inputs before use and allow for overflow when rounding up.

#![no_std]
#![feature(const_trait_impl)]

/// An unsigned integer type supported by this crate.
///
/// All primitive unsigned integers implement this sealed trait. Other crates can neither implement
/// it nor call its internal methods.
pub const trait Uint: [const] sealed::Sealed {}

mod sealed {
    /// Per-type implementations in a private module. External code cannot name or call them.
    pub const trait Sealed: Copy {
        /// See [`crate::align_up`].
        fn align_up(self, align: Self) -> Self;

        /// See [`crate::align_down`].
        fn align_down(self, align: Self) -> Self;

        /// See [`crate::is_aligned`].
        fn is_aligned(self, align: Self) -> bool;

        /// See [`crate::ceil_log2`].
        fn ceil_log2(self) -> u32;

        /// See [`crate::floor_log2`].
        fn floor_log2(self) -> u32;
    }
}

macro_rules! impl_uint {
    ($($ty:ty),* $(,)?) => {$(
        const impl sealed::Sealed for $ty {
            #[inline(always)]
            fn align_up(self, align: Self) -> Self {
                (self + (align - 1)) & !(align - 1)
            }

            #[inline(always)]
            fn align_down(self, align: Self) -> Self {
                self & !(align - 1)
            }

            #[inline(always)]
            fn is_aligned(self, align: Self) -> bool {
                self & (align - 1) == 0
            }

            #[inline(always)]
            fn ceil_log2(self) -> u32 {
                // The bit length of `n - 1` is `⌈log₂ n⌉`. Saturating subtraction handles 0 and 1
                // without branching.
                self.saturating_sub(1).bit_width()
            }

            #[inline(always)]
            fn floor_log2(self) -> u32 {
                // The bit length minus one gives `⌊log₂ n⌋`. Saturating
                // subtraction maps both 0 and 1 to 0.
                self.bit_width().saturating_sub(1)
            }
        }

        const impl Uint for $ty {}
    )*};
}

impl_uint!(u8, u16, u32, u64, u128, usize);

/// Round `value` up to a multiple of `align`.
///
/// `align` must be a non-zero power of two, and `value + (align - 1)` must not exceed the range of
/// `T`.
/// On overflow, builds with overflow checking will panic. Those without will wrap to a smaller
/// erroneous value. Values from external input must be validated for range by the caller.
#[must_use]
#[inline(always)]
pub const fn align_up<T: [const] Uint>(value: T, align: T) -> T {
    T::align_up(value, align)
}

/// Align `value` down to a multiple of `align`. The result is less than or equal to `value`, and is
/// always representable, so a checked version is not needed.
///
/// `align` must be a non-zero power of 2.
#[must_use]
#[inline(always)]
pub const fn align_down<T: [const] Uint>(value: T, align: T) -> T {
    T::align_down(value, align)
}

/// Is `value` a multiple of `align`?
///
/// `align` must be a nonzero power of two. Use `is_multiple_of` for general divisibility tests or
/// divisors that are not powers of two.
#[must_use]
#[inline(always)]
pub const fn is_aligned<T: [const] Uint>(value: T, align: T) -> bool {
    T::is_aligned(value, align)
}

/// Ceiling of the base-2 logarithm: returns the smallest `k` such that
/// `(1 << k) >= n`, i.e., `⌈log₂ n⌉`.
///
/// Both `n == 0` and `n == 1` return `0`. If `n` exceeds the highest power of two in `T`, the
/// result is `T::BITS` and `1 << k` would overflow. Check the upper bound before shifting. A buddy
/// allocator can use the page count as `n` to compute the block order.
#[must_use]
#[inline(always)]
pub const fn ceil_log2<T: [const] Uint>(n: T) -> u32 {
    T::ceil_log2(n)
}

/// Floor of the base-2 logarithm, i.e. `⌊log₂ n⌋`.
///
/// Return the largest `k` such that `(1 << k) <= n` when `n > 0`. By convention, return `0` when
/// `n == 0`.
/// The result is always less than `T::BITS`.
#[must_use]
#[inline(always)]
pub const fn floor_log2<T: [const] Uint>(n: T) -> u32 {
    T::floor_log2(n)
}
