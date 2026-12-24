// SPDX-License-Identifier: Apache-2.0
//! Constant evaluation, rounding, and saturation boundaries for time unit conversion.

#![feature(const_trait_impl)]

use core::mem::{align_of, size_of};

use moa_time::{
    MSEC_PER_SEC, NSEC_PER_MSEC, NSEC_PER_SEC, NSEC_PER_USEC, SEC_PER_DAY, SEC_PER_HOUR,
    SEC_PER_MINUTE, TimeNs, USEC_PER_MSEC, USEC_PER_SEC, msec_to_nsec, msec_to_sec, msec_to_usec,
    nsec_to_msec, nsec_to_sec, nsec_to_usec, sec_to_msec, sec_to_nsec, sec_to_usec, usec_to_msec,
    usec_to_nsec, usec_to_sec,
};

#[test]
fn time_ns_preserves_a_full_message_word() {
    const ONE_NANOSECOND: TimeNs = TimeNs::from(1);
    const SUB_MICROSECOND: TimeNs = TimeNs::from(999);

    assert_eq!(ONE_NANOSECOND.value(), 1);
    assert_eq!(SUB_MICROSECOND.value(), 999);
    assert_eq!(TimeNs::from(u64::MAX).value(), u64::MAX);
    assert_eq!(size_of::<TimeNs>(), size_of::<u64>());
    assert_eq!(align_of::<TimeNs>(), align_of::<u64>());
}

#[test]
fn unit_factors_and_rounding_agree() {
    const SECOND: u64 = sec_to_nsec(1);
    assert_eq!(SECOND, NSEC_PER_SEC);
    assert_eq!(SEC_PER_DAY, 24 * SEC_PER_HOUR);
    assert_eq!(SEC_PER_HOUR, 60 * SEC_PER_MINUTE);
    assert_eq!(SEC_PER_MINUTE, 60);
    assert_eq!(sec_to_msec(1_u64), MSEC_PER_SEC);
    assert_eq!(sec_to_usec(1_u64), USEC_PER_SEC);
    assert_eq!(msec_to_usec(1_u64), USEC_PER_MSEC);
    assert_eq!(msec_to_nsec(1_u64), NSEC_PER_MSEC);
    assert_eq!(usec_to_nsec(1_u64), NSEC_PER_USEC);
    assert_eq!(nsec_to_sec(SECOND - 1), 0);
    assert_eq!(nsec_to_msec(SECOND - 1), MSEC_PER_SEC - 1);
    assert_eq!(nsec_to_usec(SECOND - 1), USEC_PER_SEC - 1);
    assert_eq!(usec_to_msec(USEC_PER_SEC - 1), MSEC_PER_SEC - 1);
    assert_eq!(usec_to_sec(USEC_PER_SEC - 1), 0);
    assert_eq!(msec_to_sec(MSEC_PER_SEC - 1), 0);
}

#[test]
fn finer_units_saturate_at_the_input_type_width() {
    assert_eq!(sec_to_nsec(4_u32), 4_000_000_000);
    assert_eq!(sec_to_nsec(5_u32), u32::MAX);
    assert_eq!(msec_to_usec(usize::MAX), usize::MAX);
    assert_eq!(usec_to_nsec(u128::MAX), u128::MAX);
    assert_eq!(sec_to_msec(u64::MAX), u64::MAX);
}
