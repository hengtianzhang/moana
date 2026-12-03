// SPDX-License-Identifier: Apache-2.0
//! 按精确整数比例验证 tick 换算的全宽边界。

use moa_time::{NSEC_PER_SEC, Tick, TickRate};

#[test]
fn conversions_match_wide_arithmetic() {
    for hz in [1, 3, 32_768, 24_000_000, 62_500_000, NSEC_PER_SEC, 2_000_000_000, u32::MAX.into()] {
        let rate = TickRate::new(hz);
        let hz = u128::from(hz);
        let second = u128::from(NSEC_PER_SEC);
        let max = u128::from(u64::MAX);
        let boundaries = [
            0,
            1,
            3,
            16,
            125,
            second,
            max / hz,
            max / second,
            max * second / hz,
            max * hz / second,
            max,
        ];
        for boundary in boundaries {
            for value in [boundary.saturating_sub(1), boundary, boundary + 1] {
                let Ok(input) = u64::try_from(value) else { continue };
                assert_eq!(
                    rate.nanos_to_ticks_floor(input).map(Tick::value),
                    u64::try_from(value * hz / second).ok()
                );
                assert_eq!(
                    rate.nanos_to_ticks_ceil(input).map(Tick::value),
                    u64::try_from((value * hz).div_ceil(second)).ok()
                );
                assert_eq!(
                    rate.ticks_to_nanos(Tick::from(input)),
                    u64::try_from(value * second / hz).ok()
                );
            }
        }
    }
}

#[test]
#[should_panic(expected = "counter frequency")]
fn rejects_zero_frequency() {
    let _ = TickRate::new(0);
}

#[test]
#[should_panic(expected = "counter frequency")]
fn rejects_frequency_above_counter_range() {
    let _ = TickRate::new(u64::from(u32::MAX) + 1);
}
