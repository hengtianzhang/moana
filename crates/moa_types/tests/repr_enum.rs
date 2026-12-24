//! Verify discriminant values, constant evaluation, and macro hygiene via public macros.

use moa_types::repr_enum;

mod constants {
    pub(super) const VALUE: i8 = 9;
}

use constants::VALUE as value;

repr_enum! {
    /// Cover signed boundary and sparse discriminant values.
    enum Signed: i8 {
        /// Minimum.
        Minimum = -128,
        /// Negative.
        Negative = -1,
        /// Maximum.
        Maximum = 127,
    }
}

repr_enum! {
    /// Cover the entire unsigned register word.
    enum Unsigned: u64 {
        /// Zero.
        Zero = 0,
        /// Most significant bit is set.
        HighBit = 0x8000_0000_0000_0000,
        /// Maximum.
        Maximum = 0xffff_ffff_ffff_ffff,
    }
}

const _: () = {
    assert!(Signed::COUNT == 3);
    assert!(Signed::Minimum.value() == i8::MIN);
    assert!(matches!(Signed::try_from(-1), Some(Signed::Negative)));
    assert!(matches!(Signed::from(-1), Signed::Negative));
    assert!(Unsigned::Maximum.value() == u64::MAX);
    assert!(matches!(Unsigned::try_from(u64::MAX), Some(Unsigned::Maximum)));
    assert!(matches!(Unsigned::from(u64::MAX), Unsigned::Maximum));
};

#[test]
fn signed_decoding_does_not_resolve_the_parameter_as_a_caller_constant() {
    assert_eq!(value, 9);
    assert_eq!(Signed::ALL, [Signed::Minimum, Signed::Negative, Signed::Maximum]);
    for raw in i8::MIN..=i8::MAX {
        match Signed::ALL.into_iter().find(|item| item.value() == raw) {
            Some(item) => {
                assert_eq!(Signed::try_from(raw), Some(item));
                assert_eq!(Signed::from(raw), item);
            },
            None => assert_eq!(Signed::try_from(raw), None),
        }
    }
}

#[test]
fn unsigned_decoding_preserves_all_bits() {
    assert_eq!(Unsigned::ALL, [Unsigned::Zero, Unsigned::HighBit, Unsigned::Maximum]);
    for (item, raw) in
        [(Unsigned::Zero, 0), (Unsigned::HighBit, 1 << 63), (Unsigned::Maximum, u64::MAX)]
    {
        assert_eq!(item.value(), raw);
        assert_eq!(Unsigned::try_from(raw), Some(item));
        assert_eq!(Unsigned::from(raw), item);
    }
    for raw in [1, 1 << 31, (1 << 63) - 1, (1 << 63) + 1, u64::MAX - 1] {
        assert_eq!(Unsigned::try_from(raw), None);
    }
}

#[test]
#[should_panic(expected = "invalid enum discriminant")]
fn from_panics_for_an_undeclared_signed_discriminant() {
    Signed::from(0);
}

#[test]
#[should_panic(expected = "invalid enum discriminant")]
fn from_panics_for_an_undeclared_unsigned_discriminant() {
    Unsigned::from(1);
}

#[test]
fn positive_steps_cross_zero_and_reject_gaps() {
    repr_enum! {
        /// Step across zero with fixed step size.
        enum Increasing: i8, start = -3, step = 2 {
            First,
            Second,
            Third,
            Fourth,
        }
    }

    const THIRD: Option<Increasing> = Increasing::try_from(1);
    const FIRST: Increasing = Increasing::from(-3);
    assert_eq!(THIRD, Some(Increasing::Third));
    assert_eq!(FIRST, Increasing::First);
    assert_eq!(Increasing::ALL, [
        Increasing::First,
        Increasing::Second,
        Increasing::Third,
        Increasing::Fourth,
    ]);
    for (variant, raw) in Increasing::ALL.into_iter().zip([-3, -1, 1, 3]) {
        assert_eq!(variant.value(), raw);
        assert_eq!(Increasing::try_from(raw), Some(variant));
        assert_eq!(Increasing::from(raw), variant);
    }
    for raw in [i8::MIN, -4, -2, 0, 2, 4, i8::MAX] {
        assert_eq!(Increasing::try_from(raw), None);
    }
}

#[test]
fn negative_steps_work_with_unsigned_representations() {
    repr_enum! {
        /// Unsigned numbers decremented by step size to zero.
        enum Decreasing: u8, start = 9, step = -3 {
            First,
            Second,
            Third,
            Fourth,
        }
    }

    const LAST: Option<Decreasing> = Decreasing::try_from(0);
    const FIRST: Decreasing = Decreasing::from(9);
    assert_eq!(Decreasing::COUNT, 4);
    assert_eq!(LAST, Some(Decreasing::Fourth));
    assert_eq!(FIRST, Decreasing::First);
    for (variant, raw) in Decreasing::ALL.into_iter().zip([9, 6, 3, 0]) {
        assert_eq!(variant.value(), raw);
        assert_eq!(Decreasing::try_from(raw), Some(variant));
        assert_eq!(Decreasing::from(raw), variant);
    }
    for raw in [1, 2, 4, 5, 7, 8, 10, u8::MAX] {
        assert_eq!(Decreasing::try_from(raw), None);
    }
}

#[test]
fn automatic_numbering_reaches_representation_limits() {
    repr_enum! {
        /// Increment to unsigned upper limit.
        enum UnsignedMaximum: u128,
        start = 0xffff_ffff_ffff_ffff_ffff_ffff_ffff_fffe, step = 1 {
            First,
            Last,
        }
    }

    repr_enum! {
        /// Decrement to signed lower bound.
        enum SignedMinimum: i128,
        start = -0x7fff_ffff_ffff_ffff_ffff_ffff_ffff_ffff, step = -1 {
            First,
            Last,
        }
    }

    repr_enum! {
        /// Increment to signed upper limit.
        enum SignedMaximum: i8, start = 126, step = 1 {
            First,
            Last,
        }
    }

    repr_enum! {
        /// A single variant does not need to compute the next number.
        enum Single: u8, start = 255, step = 1 {
            Only,
        }
    }

    assert_eq!(UnsignedMaximum::ALL, [UnsignedMaximum::First, UnsignedMaximum::Last]);
    assert_eq!(UnsignedMaximum::Last.value(), u128::MAX);
    assert_eq!(UnsignedMaximum::try_from(u128::MAX), Some(UnsignedMaximum::Last));
    assert_eq!(UnsignedMaximum::from(u128::MAX), UnsignedMaximum::Last);
    assert_eq!(UnsignedMaximum::try_from(u128::MAX - 2), None);
    assert_eq!(SignedMinimum::ALL, [SignedMinimum::First, SignedMinimum::Last]);
    assert_eq!(SignedMinimum::Last.value(), i128::MIN);
    assert_eq!(SignedMinimum::try_from(i128::MIN), Some(SignedMinimum::Last));
    assert_eq!(SignedMinimum::from(i128::MIN), SignedMinimum::Last);
    assert_eq!(SignedMinimum::try_from(i128::MIN + 2), None);
    assert_eq!(SignedMaximum::ALL, [SignedMaximum::First, SignedMaximum::Last]);
    assert_eq!(SignedMaximum::Last.value(), i8::MAX);
    assert_eq!(SignedMaximum::try_from(i8::MAX), Some(SignedMaximum::Last));
    assert_eq!(SignedMaximum::from(i8::MAX), SignedMaximum::Last);
    assert_eq!(Single::ALL, [Single::Only]);
    assert_eq!(Single::Only.value(), u8::MAX);
    assert_eq!(Single::try_from(u8::MAX), Some(Single::Only));
    assert_eq!(Single::from(u8::MAX), Single::Only);
}

#[test]
fn automatic_numbering_ignores_the_callers_assert_macro() {
    // The caller's named macro intentionally inverts the condition. Internal step length checking
    // must use core's assertions.
    macro_rules! assert {
        ($condition:expr, $message:literal) => {
            ::core::assert!(!$condition, $message);
        };
    }

    repr_enum! {
        enum Increasing: u8, start = 1, step = 2 {
            First,
            Last,
        }
    }

    repr_enum! {
        enum Decreasing: i8, start = -1, step = -2 {
            First,
            Last,
        }
    }

    assert!(false, "caller assertion uses its own semantics");
    assert_eq!(Increasing::ALL, [Increasing::First, Increasing::Last]);
    assert_eq!(Increasing::Last.value(), 3);
    assert_eq!(Increasing::try_from(3), Some(Increasing::Last));
    assert_eq!(Increasing::from(1), Increasing::First);
    assert_eq!(Decreasing::ALL, [Decreasing::First, Decreasing::Last]);
    assert_eq!(Decreasing::Last.value(), -3);
    assert_eq!(Decreasing::try_from(-3), Some(Decreasing::Last));
    assert_eq!(Decreasing::from(-1), Decreasing::First);
}

#[test]
fn forwarding_macros_preserve_public_method_names() {
    macro_rules! declaration {
        ($name:ident, $stepped:ident) => {
            repr_enum! {
                /// Declarations forwarded via outer macro.
                enum $name: u8 {
                    /// The only variant.
                    Item = 3,
                }
            }

            repr_enum! {
                /// Automatically numbered declarations forwarded via outer macro.
                enum $stepped: i64, start = -1, step = -1 {
                    First,
                    Last,
                }
            }
        };
    }

    declaration!(Forwarded, Stepped);
    assert_eq!(Forwarded::ALL, [Forwarded::Item]);
    assert_eq!(Forwarded::try_from(3), Some(Forwarded::Item));
    assert_eq!(Forwarded::from(3), Forwarded::Item);
    assert_eq!(Forwarded::Item.value(), 3);
    assert_eq!(Stepped::ALL, [Stepped::First, Stepped::Last]);
    assert_eq!(Stepped::try_from(-2), Some(Stepped::Last));
    assert_eq!(Stepped::from(-2), Stepped::Last);
    assert_eq!(Stepped::Last.value(), -2);
}
