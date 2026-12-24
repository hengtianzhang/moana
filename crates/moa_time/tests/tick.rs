// SPDX-License-Identifier: Apache-2.0
//! Verify tick conversion at full width boundaries using exact integer ratios.

use moa_time::{NSEC_PER_SEC, Tick, TickRate, TimeNs};

#[test]
fn rejects_zero_frequency() {
    assert!(TickRate::new(0).is_none());
}

#[test]
fn conversions_match_wide_arithmetic() {
    for hz in [
        1,
        3,
        32_768,
        24_000_000,
        62_500_000,
        900_000_000,
        u32::try_from(NSEC_PER_SEC).unwrap(),
        2_000_000_000,
        u32::MAX,
    ] {
        let rate = TickRate::new(hz).unwrap();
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
                    rate.nanos_to_ticks_floor(TimeNs::from(input)).map(Tick::value),
                    u64::try_from(value * hz / second).ok()
                );
                assert_eq!(
                    rate.nanos_to_ticks_ceil(TimeNs::from(input)).map(Tick::value),
                    u64::try_from((value * hz).div_ceil(second)).ok()
                );
                assert_eq!(
                    rate.ticks_to_nanos_floor(Tick::from(input)),
                    u64::try_from(value * second / hz).ok().map(TimeNs::from)
                );
                assert_eq!(
                    rate.ticks_to_nanos_ceil(Tick::from(input)),
                    u64::try_from((value * second).div_ceil(hz)).ok().map(TimeNs::from)
                );
                assert_eq!(
                    rate.saturating_ticks_to_nanos_floor(Tick::from(input)),
                    TimeNs::from(u64::try_from(value * second / hz).unwrap_or(u64::MAX))
                );
                assert_eq!(
                    rate.saturating_ticks_to_nanos_ceil(Tick::from(input)),
                    TimeNs::from(u64::try_from((value * second).div_ceil(hz)).unwrap_or(u64::MAX))
                );
            }
        }
    }
}
