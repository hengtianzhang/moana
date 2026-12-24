//! Public interface and hygiene testing of transparent packaging macros.

use core::mem::{align_of, size_of};

use moa_types::newtype;

mod constants {
    pub(super) const VALUE: usize = 9;
}

use constants::VALUE as value;

newtype! {
    /// Save the original register word.
    struct Word(u64);
}

newtype! {
    /// Constants from the caller are still resolved within their original scope in the type.
    struct Bytes([u8; value]);
}

const WORD: Word = Word::from(u64::MAX);
const BYTES: Bytes = Bytes::from([7; value]);

#[test]
fn wrapping_preserves_values_and_layout() {
    assert_eq!(WORD.value(), u64::MAX);
    assert_eq!(size_of::<Word>(), size_of::<u64>());
    assert_eq!(align_of::<Word>(), align_of::<u64>());
    assert!(Word::from(1) < Word::from(2));
    assert_eq!(BYTES.value(), [7; value]);
    assert_eq!(size_of::<Bytes>(), 9);
}

#[test]
fn a_ranged_newtype_checks_both_bounds_in_const_contexts() {
    newtype! {
        struct Offset(i64), range = -3..=2;
    }

    const MIN: Option<Offset> = Offset::try_from(-3);
    const MAX: Option<Offset> = Offset::try_from(2);
    assert_eq!(MIN.unwrap().value(), -3);
    assert_eq!(MAX.unwrap().value(), 2);
    assert_eq!(Offset::try_from(-4), None);
    assert_eq!(Offset::try_from(3), None);
}

#[test]
fn forwarded_declarations_keep_their_public_method_names() {
    macro_rules! declaration {
        ($name:ident) => {
            newtype! {
                /// Types forwarded via the outer macro.
                struct $name(u64);
            }
        };
    }

    declaration!(Forwarded);
    assert_eq!(Forwarded::from(42).value(), 42);
}
