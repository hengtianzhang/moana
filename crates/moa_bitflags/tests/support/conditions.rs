//! In scenarios where public interfaces for conditional attributes and caller namespaces are
//! exposed, reuse is possible across both host and target sides.

moa_bitflags::bitflags! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Flags: u8 {
        const ACTIVE = 1;
        #[cfg(any())]
        const DISABLED = 2;
        #[cfg(any())]
        const UNAVAILABLE = unavailable::VALUE;
        #[cfg_attr(all(), cfg(any()))]
        const CONDITIONAL = 4;
        #[cfg_attr(all(), doc = "nested", cfg_attr(all(), cfg(any()),))]
        const NESTED = unavailable::VALUE;
        #[cfg_attr(any(), cfg(any()))]
        const RETAINED = 8;
        #[cfg_attr(all(), cfg(all()), doc = "enabled")]
        const COMBINED = Self::ACTIVE.value() | Self::RETAINED.value();
    }

    #[cfg(any())]
    struct Disabled: unavailable::Word {
        const VALUE = unavailable::VALUE;
    }

    #[cfg_attr(all(), derive(Debug), cfg(any()))]
    struct Disabled: unavailable::Word {
        const VALUE = unavailable::VALUE;
    }

    #[cfg_attr(all(), cfg_attr(all(), cfg(any()), derive(Debug),))]
    struct Disabled: unavailable::Word {
        const VALUE = unavailable::VALUE;
    }

    #[cfg_attr(any(), cfg(any()))]
    #[cfg_attr(all(), cfg(all()), derive(Clone, Copy, Debug, PartialEq, Eq))]
    struct Disabled: u8 {
        const VALUE = 1;
    }

    #[derive(Clone, Copy, Debug)]
    struct NoFlags: u8 {}

    #[derive(Clone, Copy, Debug)]
    struct AllDisabled: u8 {
        #[cfg_attr(all(), cfg(any()))]
        const VALUE = unavailable::VALUE;
    }
}

const KNOWN: u8 = Flags::all().value();
const CHECKED: Option<Flags> = Flags::try_from(2);
const TRUNCATED: u8 = Flags::from_truncated(u8::MAX).value();

pub(super) fn flag_conditions() {
    assert_eq!(KNOWN, 9);
    assert_eq!(CHECKED, None);
    assert_eq!(TRUNCATED, 9);
    assert_eq!(Flags::COMBINED.value(), 9);
    assert_eq!(Flags::try_from(9), Some(Flags::COMBINED));
    assert!(Flags::try_from(4).is_none());
    assert_eq!((!Flags::empty()).value(), 9);
    assert_eq!((!Flags::ACTIVE).value(), 8);
}

pub(super) fn type_conditions() {
    assert_eq!(Disabled::all(), Disabled::VALUE);
    let mut value = Disabled::empty();
    value |= Disabled::VALUE;
    value &= Disabled::VALUE;
    value ^= Disabled::VALUE;
    value -= Disabled::VALUE;
    assert_eq!(value, Disabled::empty());
    assert_eq!((!value).value(), 1);
}

pub(super) fn empty_conditions() {
    assert_eq!(NoFlags::all().value(), 0);
    assert_eq!(AllDisabled::all().value(), 0);
    assert!(AllDisabled::try_from(1).is_none());
    assert_eq!(AllDisabled::from_truncated(u8::MAX).value(), 0);
    assert_eq!((!AllDisabled::empty()).value(), 0);
}

pub(super) fn caller_names() {
    // Multiple types within the same call, and local types with names matching
    // standard library types/modules.
    moa_bitflags::bitflags! {
        #[derive(Clone, Copy, Debug)]
        struct Option: u8 { const VALUE = 1; }
        #[derive(Clone, Copy, Debug)]
        struct BitOr: u8 { const VALUE = 2; }
        #[derive(Clone, Copy, Debug)]
        struct __Option: u8 { const VALUE = 4; }
    }
    let __moa_ops = 7;
    assert_eq!(Option::try_from(1).unwrap().value(), 1);
    assert_eq!((Option::VALUE | Option::empty()).value(), 1);
    assert_eq!((BitOr::VALUE | BitOr::empty()).value(), 2);
    assert_eq!(__Option::try_from(4).unwrap().value(), 4);
    assert_eq!(__moa_ops, 7);
}

#[no_implicit_prelude]
mod without_prelude {
    extern crate core;
    extern crate moa_bitflags;

    moa_bitflags::bitflags! {
        #[derive(core::fmt::Debug)]
        struct Flags: u8 { const VALUE = 1; }
    }

    pub(super) fn exercise() {
        core::assert_eq!(Flags::try_from(1).unwrap().value(), 1);
        core::assert_eq!((Flags::VALUE | Flags::empty()).value(), 1);
    }
}

pub(super) fn no_prelude() {
    without_prelude::exercise();
}

mod imported_constants {
    mod constants {
        pub(super) const MASK: u8 = 1;
        pub(super) const ENABLED: bool = true;
    }

    use constants::{ENABLED as value, MASK as bits, MASK as mask, MASK as other, MASK as rhs};

    moa_bitflags::bitflags! {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        struct Flags: u8 {
            const ACTIVE = mask;
            #[cfg_attr(all(), cfg(all()))]
            const COMBINED = mask | 4;
            #[cfg(any())]
            const DISABLED = unavailable::VALUE;
        }
    }

    const KNOWN: u8 = Flags::all().value();

    pub(super) fn exercise() {
        assert_eq!(KNOWN, 5);
        assert_eq!(Flags::ACTIVE.value(), mask);
        assert_eq!(Flags::ACTIVE.value(), bits | other | rhs);
        assert_eq!(Flags::try_from(5), Some(Flags::COMBINED));
        assert!(Flags::try_from(2).is_none());
        assert_eq!(Flags::from_truncated(u8::MAX).value(), 5);
        assert_eq!(Flags::from(8).value(), 8);
        assert_eq!((!Flags::ACTIVE).value(), 4);

        let mut flags = Flags::empty();
        flags.set(Flags::COMBINED, value);
        assert_eq!(flags, Flags::COMBINED);
        flags.set(Flags::ACTIVE, false);
        assert_eq!(flags.value(), 4);
        assert!(!flags.contains(Flags::ACTIVE));
        assert!(flags.intersects(Flags::COMBINED));
        assert_eq!((flags | Flags::ACTIVE).value(), 5);
        flags ^= Flags::COMBINED;
        assert_eq!(flags, Flags::ACTIVE);
    }
}

pub(super) fn imported_constant_names() {
    imported_constants::exercise();
}
