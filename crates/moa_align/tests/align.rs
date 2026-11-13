//! `moa_align` 公开对齐与取整原语的边界与不变量测试。

// 在 const 上下文调用泛型原语需要调用方 crate 启用该 feature。
#![feature(const_trait_impl)]

use moa_align::{align_down, align_up, ceil_log2, checked_align_up, is_aligned};

#[test]
fn align_up_rounds_to_next_boundary() {
    assert_eq!(align_up(0usize, 1), 0);
    assert_eq!(align_up(0usize, 16), 0);
    assert_eq!(align_up(1usize, 16), 16);
    assert_eq!(align_up(16usize, 16), 16);
    assert_eq!(align_up(17usize, 16), 32);

    let highest_aligned = usize::MAX - 15;
    assert_eq!(align_up(highest_aligned - 1, 16), highest_aligned);
    assert_eq!(align_up(highest_aligned, 16), highest_aligned);
}

#[test]
fn checked_align_up_rounds_to_next_boundary() {
    assert_eq!(checked_align_up(0usize, 1), Some(0));
    assert_eq!(checked_align_up(0usize, 16), Some(0));
    assert_eq!(checked_align_up(1usize, 16), Some(16));
    assert_eq!(checked_align_up(16usize, 16), Some(16));
    assert_eq!(checked_align_up(17usize, 16), Some(32));
    assert_eq!(checked_align_up(usize::MAX, 1), Some(usize::MAX));
}

#[test]
fn align_down_rounds_to_previous_boundary() {
    assert_eq!(align_down(0usize, 1), 0);
    assert_eq!(align_down(0usize, 16), 0);
    assert_eq!(align_down(15usize, 16), 0);
    assert_eq!(align_down(16usize, 16), 16);
    assert_eq!(align_down(17usize, 16), 16);
    assert_eq!(align_down(usize::MAX, 16), usize::MAX - 15);
}

#[test]
fn is_aligned_recognizes_aligned_values() {
    assert!(is_aligned(0usize, 4096));
    assert!(is_aligned(4096usize, 4096));
    assert!(is_aligned(8192usize, 4096));
    assert!(!is_aligned(1usize, 4096));
    assert!(!is_aligned(4095usize, 4096));
    assert!(!is_aligned(4097usize, 4096));
}

#[test]
fn alignment_operations_preserve_their_invariants() {
    for align in [1usize, 2, 4, 8, 16, 64, 256, 4096] {
        for value in 0..=8192 {
            let down = align_down(value, align);
            let up = align_up(value, align);

            assert_eq!(checked_align_up(value, align), Some(up));
            assert!(is_aligned(down, align));
            assert!(is_aligned(up, align));
            assert!(down <= value);
            assert!(up >= value);
            assert!(value - down < align);
            assert!(up - value < align);
            assert_eq!(is_aligned(value, align), down == value);
        }
    }
}

#[test]
fn ceil_log2_rounds_up_to_the_next_power_of_two() {
    for (n, expected) in
        [(0usize, 0), (1, 0), (2, 1), (3, 2), (4, 2), (5, 3), (7, 3), (8, 3), (9, 4)]
    {
        assert_eq!(ceil_log2(n), expected);
    }

    for n in 2usize..=4096 {
        let capacity = 1usize << ceil_log2(n);

        assert!(capacity >= n);
        assert!(capacity >> 1 < n);
    }
}

/// 每种无符号类型在其自身取值上限处的行为。
macro_rules! limit_tests {
    ($($name:ident: $ty:ty),* $(,)?) => {$(
        mod $name {
            use moa_align::{align_down, align_up, ceil_log2, checked_align_up, is_aligned};

            const HIGHEST_POWER: $ty = 1 << (<$ty>::BITS - 1);

            #[test]
            fn align_up_reaches_the_highest_boundary() {
                let highest_aligned = <$ty>::MAX - 15;
                assert_eq!(align_up(highest_aligned - 1, 16), highest_aligned);
                assert_eq!(align_up(HIGHEST_POWER - 1, HIGHEST_POWER), HIGHEST_POWER);
            }

            #[test]
            fn checked_align_up_reports_overflow() {
                let highest_aligned = <$ty>::MAX - 15;
                assert_eq!(checked_align_up(highest_aligned, 16), Some(highest_aligned));
                assert_eq!(checked_align_up(highest_aligned + 1, 16), None);
                assert_eq!(checked_align_up(<$ty>::MAX, 2), None);
                assert_eq!(checked_align_up(<$ty>::MAX, 1), Some(<$ty>::MAX));
                assert_eq!(checked_align_up(HIGHEST_POWER, HIGHEST_POWER), Some(HIGHEST_POWER));
                assert_eq!(checked_align_up(HIGHEST_POWER + 1, HIGHEST_POWER), None);
            }

            #[test]
            fn align_down_and_is_aligned_cover_the_full_range() {
                assert_eq!(align_down(<$ty>::MAX, 16), <$ty>::MAX - 15);
                assert_eq!(align_down(<$ty>::MAX, HIGHEST_POWER), HIGHEST_POWER);
                assert!(is_aligned(HIGHEST_POWER, HIGHEST_POWER));
                assert!(!is_aligned(<$ty>::MAX, 2));
            }

            #[test]
            fn ceil_log2_is_exact_on_powers_of_two() {
                for k in 0..<$ty>::BITS {
                    let power: $ty = 1 << k;

                    assert_eq!(ceil_log2(power), k);
                    assert_eq!(ceil_log2(power + 1), k + 1);
                }
                assert_eq!(ceil_log2(<$ty>::MIN), 0);
                assert_eq!(ceil_log2(<$ty>::MAX), <$ty>::BITS);
            }
        }
    )*};
}

limit_tests! {
    u8_limits: u8,
    u16_limits: u16,
    u32_limits: u32,
    u64_limits: u64,
    u128_limits: u128,
    usize_limits: usize,
}

const CONST_ALIGNED: u32 = align_up(17u32, 16);

#[test]
fn primitives_are_usable_in_const_context() {
    const DOWN: u64 = align_down(4097u64, 4096);
    const CHECKED: Option<usize> = checked_align_up(usize::MAX, 2);
    const ORDER: u32 = ceil_log2(5u8);

    assert_eq!(CONST_ALIGNED, 32);
    assert_eq!(DOWN, 4096);
    assert_eq!(CHECKED, None);
    assert_eq!(ORDER, 3);
    const { assert!(is_aligned(64u16, 16)) };
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "attempt to add with overflow")]
fn align_up_panics_on_overflow_with_overflow_checks() {
    let _ = align_up(usize::MAX, 16);
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "assertion failed: align.is_power_of_two()")]
fn align_up_rejects_zero_alignment() {
    let _ = align_up(1usize, 0);
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "assertion failed: align.is_power_of_two()")]
fn checked_align_up_rejects_zero_alignment() {
    let _ = checked_align_up(1u64, 0);
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "assertion failed: align.is_power_of_two()")]
fn align_down_rejects_non_power_of_two_alignment() {
    let _ = align_down(1u32, 3);
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "assertion failed: align.is_power_of_two()")]
fn is_aligned_rejects_non_power_of_two_alignment() {
    let _ = is_aligned(1usize, 3);
}
