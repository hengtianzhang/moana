//! Integration test for `moa_bitflags::bitflags!`:

moa_bitflags::bitflags! {
    /// Basic privileges and combination constants.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Perms: u32 {
        /// Readable.
        const R = 1 << 0;
        /// Writable.
        const W = 1 << 1;
        /// Executable.
        const X = 1 << 2;
        /// Readable and writable.
        const RW = Self::R.value() | Self::W.value();
    }

    // The underlying type is usize. Include the high bits.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Big: usize {
        const HI = 1 << (usize::BITS - 1);
    }
}

#[test]
fn basic_ops() {
    let p = Perms::R | Perms::W;
    assert_eq!(p.value(), 0b011);
    assert!(p.contains(Perms::R));
    assert!(p.contains(Perms::W));
    assert!(p.contains(Perms::RW));
    assert!(!p.contains(Perms::X));
    assert!(p.intersects(Perms::W));
    assert_eq!((p - Perms::W).value(), Perms::R.value());
    assert_eq!((p & Perms::W).value(), Perms::W.value());
    assert_eq!((p ^ Perms::R).value(), Perms::W.value());
}

#[test]
fn combo_const_and_all() {
    assert_eq!(Perms::RW.value(), 0b011);
    // OR all declared bits. Composite constants do not change the result.
    assert_eq!(Perms::all().value(), 0b111);
    assert_eq!((!Perms::R).value(), 0b110); // Not masks off unknown bits.
}

#[test]
fn try_from_variants() {
    assert_eq!(Perms::try_from(0b101).map(Perms::value), Some(0b101));
    assert!(Perms::try_from(0b1000).is_none()); // Contains an unknown bit.
    assert_eq!(Perms::from_truncated(0b1101).value(), 0b101); // Discard unknown bits.
    assert_eq!(Perms::from(0b1101).value(), 0b1101); // Preserve all bits.
}

#[test]
fn mutating() {
    let mut p = Perms::empty();
    assert!(p.is_empty());
    p.insert(Perms::R);
    p.set(Perms::X, true);
    p.toggle(Perms::W);
    assert_eq!(p.value(), 0b111);
    p.remove(Perms::X);
    assert_eq!(p.value(), 0b011);
}

#[test]
fn empty_is_zero() {
    assert_eq!(Perms::empty().value(), 0);
}

#[test]
fn usize_backing() {
    assert_eq!(Big::HI.value(), 1usize << (usize::BITS - 1));
}

// Each operator has a corresponding const fn method for use in const contexts.
const UNION: Perms = Perms::R.union(Perms::W);
const INTERSECTION: Perms = Perms::RW.intersection(Perms::W);
const DIFFERENCE: Perms = Perms::RW.difference(Perms::W);
const SYMMETRIC: Perms = Perms::RW.symmetric_difference(Perms::all());
const COMPLEMENT: Perms = Perms::R.complement();
const IS_ALL: [bool; 2] = [Perms::all().is_all(), Perms::RW.is_all()];

#[test]
fn const_methods_match_operators() {
    assert_eq!(UNION, Perms::R | Perms::W);
    assert_eq!(INTERSECTION, Perms::RW & Perms::W);
    assert_eq!(DIFFERENCE, Perms::RW - Perms::W);
    assert_eq!(SYMMETRIC, Perms::RW ^ Perms::all());
    assert_eq!(SYMMETRIC, Perms::X);
    assert_eq!(COMPLEMENT, !Perms::R);
    assert_eq!(IS_ALL, [true, false]);
}

#[test]
fn predicates_cover_negative_cases() {
    assert!(Perms::R.contains(Perms::empty()));
    assert!(Perms::empty().contains(Perms::empty()));
    assert!(!Perms::R.intersects(Perms::W));
    assert!(!Perms::R.intersects(Perms::empty()));
    assert!(!Perms::R.is_empty());

    let mut p = Perms::all();
    p.set(Perms::W, false);
    assert_eq!(p, Perms::R | Perms::X);
}

#[test]
fn operator_assign_matches_operators() {
    let mut p = Perms::R;
    p |= Perms::W;
    assert_eq!(p, Perms::RW);
    p ^= Perms::X;
    assert_eq!(p, Perms::all());
    p -= Perms::R;
    assert_eq!(p, Perms::W | Perms::X);
    p &= Perms::W;
    assert_eq!(p, Perms::W);
}

#[test]
fn unknown_bits_survive_except_complement() {
    const UNKNOWN: u32 = 1 << 31;
    let p = Perms::from(UNKNOWN | Perms::RW.value());

    // Normal bit operations preserve unknown bits
    assert_eq!((p - Perms::W).value(), UNKNOWN | Perms::R.value());
    assert_eq!(p.difference(Perms::W).value(), UNKNOWN | Perms::R.value());
    assert_eq!((p | Perms::X).value(), UNKNOWN | Perms::all().value());
    assert_eq!((p ^ Perms::R).value(), UNKNOWN | Perms::W.value());
    let mut removed = p;
    removed.remove(Perms::W);
    assert_eq!(removed.value(), UNKNOWN | Perms::R.value());

    // The complement is truncated to the declared bits, so `& !X` will
    // inadvertently clear unknown bits.
    assert_eq!((!p).value(), Perms::X.value());
    assert_eq!(p.complement().value(), Perms::X.value());
    assert_eq!((p & !Perms::W).value(), Perms::R.value());

    // all/is_all only examines the bits that are declared
    assert!(!p.is_all());
    assert!((p | Perms::X).is_all());
    assert!(Perms::try_from(p.value()).is_none());
    assert_eq!(Perms::from_truncated(p.value()), Perms::RW);
}
