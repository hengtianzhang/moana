// SPDX-License-Identifier: Apache-2.0
//! A macro declaring a transparent integer capability type.
//!
//! [`bitflags!`] generates associated constants, bit operations, and corresponding constant
//! methods. Each value stores a single underlying integer, with bit operations applied
//! directly to that integer.
//!
//! # Declaration
//!
//! Use `pub struct Flags: u64 { const READ = 1. Const WRITE = 2; }` to declare flags, and
//! optionally add attributes like `#[derive(Clone, Copy, Debug, PartialEq, Eq)]` as needed.
//! Composed constants are expressed using underlying integers, for example
//! `const RW = Self::READ.value() | Self::WRITE.value();`.
//!
//! # Conversion and unknown bits
//!
//! - `value` returns a full integer.
//! - `from` Construct from an integer, preserving unknown bits unchanged.
//! - `try_from` checks known bit ranges and returns `None` if unknown bits are present.
//! - `from_truncated` constructs from an integer, discarding unknown bits.
//!
//! `empty` returns an empty set, `all` returns the union of all declared bits, `is_all` checks only
//! the declared bits.
//! `contains` checks containment relationship, `intersects` checks for existence of overlap,
//! `is_empty` checks whether the entire integer is zero.
//!
//! # Bitwise operations
//!
//! `|`, `&`, `^`, `-`, `!` correspond to the following constant methods:
//! `union`, `intersection`, `symmetric_difference`, `difference`, `complement`.
//! Provides corresponding assignment operators in addition to `!`. In-place modifications use
//! `insert`, `remove`, `toggle`, and `set`.
//!
//! Standard set operations preserve unknown bits from operands. Complement `!` and `complement`
//! truncate to the declared bits. Thus `flags & !mask` clears unknown bits. To clear only specified
//! bits, use `flags - mask` or `remove`.

#![no_std]
// Declares a macro to provide hygienic parameter names, avoiding parsing into the
// caller's named constants.
#![feature(decl_macro)]

// The macro expands using two segments of $crate paths to locate standard library items, avoiding
// local imports that could obscure the type names used by callers.
#[doc(hidden)]
pub use core::ops::{
    BitAnd as __BitAnd, BitAndAssign as __BitAndAssign, BitOr as __BitOr,
    BitOrAssign as __BitOrAssign, BitXor as __BitXor, BitXorAssign as __BitXorAssign, Not as __Not,
    Sub as __Sub, SubAssign as __SubAssign,
};
#[doc(hidden)]
pub use core::option::Option as __Option;

// Pass only the bound identifier, method name, and call site expression retain their
// original parsing context.
#[doc(hidden)]
pub macro __with_bindings($callback:path, [$($args:tt)*]) {
    $callback!($($args)* [bits other rhs value]);
}

/// Define one or more transparent integer flag types.
///
/// Syntax is `struct Name: Integer { const FLAG = expression; ... }`, where both types and flags
/// can have attributes, supporting `cfg` and nested `cfg_attr`.
/// Disabled flags do not participate in known bit masks and are not evaluated in their expressions.
///
/// Derivation is explicitly declared by the caller. Macros do not automatically add traits such as
/// `Copy` or `Debug`.
/// All generated methods can be used in constant context, and operators are usable in regular
/// expressions.
/// The method and undefined bit rules are detailed in the crate documentation.
#[macro_export]
macro_rules! bitflags {
    (
        $(
            $(#[$($outer:tt)*])*
            $vis:vis struct $Name:ident : $T:ty {
                $(
                    $(#[$($inner:tt)*])*
                    const $Flag:ident = $value:expr;
                )*
            }
        )*
    ) => {
        // The method name is captured before entering the hygienic internal macro, preserving the
        // name visible to the caller.
        $crate::__with_bindings!($crate::bitflags, [@__emit [
            empty all value try_from from_truncated from is_empty is_all
            contains intersects union intersection difference symmetric_difference
            complement insert remove toggle set
        ] {
            $(
                $(#[$($outer)*])*
                $vis struct $Name: $T {
                    $(
                        $(#[$($inner)*])*
                        const $Flag = $value;
                    )*
                }
            )*
        }]);
    };
    (@__emit [
        $fn_empty:ident $fn_all:ident $fn_value:ident $fn_try_from:ident
        $fn_from_truncated:ident $fn_from:ident $fn_is_empty:ident $fn_is_all:ident
        $fn_contains:ident $fn_intersects:ident $fn_union:ident $fn_intersection:ident
        $fn_difference:ident $fn_symmetric_difference:ident $fn_complement:ident
        $fn_insert:ident $fn_remove:ident $fn_toggle:ident $fn_set:ident
    ] {
        $(
            $(#[$($outer:tt)*])*
            $vis:vis struct $Name:ident : $T:ty {
                $(
                    $(#[$($inner:tt)*])*
                    const $Flag:ident = $value:expr;
                )*
            }
        )*
    } [$bits:ident $other:ident $rhs:ident $enabled:ident]
    ) => {
        $(
            $crate::bitflags!(@__cfg [$($($outer)*,)*] {
                $(#[$($outer)*])*
                #[repr(transparent)]
                $vis struct $Name($T);

                impl $Name {
                    $(
                        $(#[$($inner)*])*
                        pub const $Flag: Self = Self($value);
                    )*

                    // Bitmask values are evaluated at compile time and shared
                    // among methods and operators.
                    const __MOA_ALL: $T = 0 $(|
                        $crate::bitflags!(@__value [$($($inner)*,)*] { $value })
                    )*;

                    /// Empty set (all bits cleared).
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_empty() -> Self {
                        Self(0)
                    }

                    /// The bitwise OR of all declared flags.
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_all() -> Self {
                        Self(Self::__MOA_ALL)
                    }

                    /// Get the underlying integer bit value.
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_value(self) -> $T {
                        self.0
                    }

                    /// From a integer construction. Returns `None` if unknown bits are present.
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_try_from($bits: $T) -> $crate::__Option<Self> {
                        use $crate::__Option as Option;

                        if $bits & !Self::__MOA_ALL == 0 {
                            Option::Some(Self($bits))
                        } else {
                            Option::None
                        }
                    }

                    /// From integer construction, discard unknown bits.
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_from_truncated($bits: $T) -> Self {
                        Self($bits & Self::__MOA_ALL)
                    }

                    /// From a integer construction, preserve all bits (including unknown bits).
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_from($bits: $T) -> Self {
                        Self($bits)
                    }

                    /// Is empty set.
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_is_empty(self) -> bool {
                        self.0 == 0
                    }

                    /// Whether all declared bits are included. Undefined bits
                    /// do not affect the result.
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_is_all(self) -> bool {
                        self.0 & Self::__MOA_ALL == Self::__MOA_ALL
                    }

                    /// Whether all bits of `other` are included.
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_contains(self, $other: Self) -> bool {
                        self.0 & $other.0 == $other.0
                    }

                    /// Return whether any bit is set in both this value and `other`.
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_intersects(self, $other: Self) -> bool {
                        self.0 & $other.0 != 0
                    }

                    /// Union (`self | other`).
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_union(self, $other: Self) -> Self {
                        Self(self.0 | $other.0)
                    }

                    /// Intersection (`self & other`).
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_intersection(self, $other: Self) -> Self {
                        Self(self.0 & $other.0)
                    }

                    /// Set difference (`self - other`, i.e. `self & !other.value()`), retains
                    /// unknown bits of `self`.
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_difference(self, $other: Self) -> Self {
                        Self(self.0 & !$other.0)
                    }

                    /// Symmetric difference (`self ^ other`), unknown bits participate in the
                    /// operation as normal bits.
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_symmetric_difference(self, $other: Self) -> Self {
                        Self(self.0 ^ $other.0)
                    }

                    /// Complement (`!self`), result truncated to declared bits.
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_complement(self) -> Self {
                        Self(!self.0 & Self::__MOA_ALL)
                    }

                    /// In-place bitwise OR with `other`.
                    #[inline(always)]
                    pub const fn $fn_insert(&mut self, $other: Self) {
                        self.0 |= $other.0;
                    }

                    /// Clear the bits of `other` in place.
                    #[inline(always)]
                    pub const fn $fn_remove(&mut self, $other: Self) {
                        self.0 &= !$other.0;
                    }

                    /// In-place flip of `other` bits.
                    #[inline(always)]
                    pub const fn $fn_toggle(&mut self, $other: Self) {
                        self.0 ^= $other.0;
                    }

                    /// Set or clear based on `value`.
                    #[inline(always)]
                    pub const fn $fn_set(&mut self, $other: Self, $enabled: bool) {
                        if $enabled {
                            self.$fn_insert($other);
                        } else {
                            self.$fn_remove($other);
                        }
                    }
                }

                impl $crate::__BitOr for $Name {
                    type Output = Self;

                    #[inline(always)]
                    fn bitor(self, $rhs: Self) -> Self {
                        Self(self.0 | $rhs.0)
                    }
                }

                impl $crate::__BitOrAssign for $Name {
                    #[inline(always)]
                    fn bitor_assign(&mut self, $rhs: Self) {
                        self.0 |= $rhs.0;
                    }
                }

                impl $crate::__BitAnd for $Name {
                    type Output = Self;

                    #[inline(always)]
                    fn bitand(self, $rhs: Self) -> Self {
                        Self(self.0 & $rhs.0)
                    }
                }

                impl $crate::__BitAndAssign for $Name {
                    #[inline(always)]
                    fn bitand_assign(&mut self, $rhs: Self) {
                        self.0 &= $rhs.0;
                    }
                }

                impl $crate::__BitXor for $Name {
                    type Output = Self;

                    #[inline(always)]
                    fn bitxor(self, $rhs: Self) -> Self {
                        Self(self.0 ^ $rhs.0)
                    }
                }

                impl $crate::__BitXorAssign for $Name {
                    #[inline(always)]
                    fn bitxor_assign(&mut self, $rhs: Self) {
                        self.0 ^= $rhs.0;
                    }
                }

                impl $crate::__Sub for $Name {
                    type Output = Self;

                    #[inline(always)]
                    fn sub(self, $rhs: Self) -> Self {
                        Self(self.0 & !$rhs.0)
                    }
                }

                impl $crate::__SubAssign for $Name {
                    #[inline(always)]
                    fn sub_assign(&mut self, $rhs: Self) {
                        self.0 &= !$rhs.0;
                    }
                }

                impl $crate::__Not for $Name {
                    type Output = Self;

                    #[inline(always)]
                    fn not(self) -> Self {
                        Self(!self.0 & Self::__MOA_ALL)
                    }
                }
            });
        )*
    };

    // Apply field attributes only to the expanded group. Derive, repr, doc, etc. remain on the
    // original declaration.
    (@__cfg [] { $($body:tt)* }) => {
        $($body)*
    };
    (@__cfg [, $($rest:tt)*] { $($body:tt)* }) => {
        $crate::bitflags!(@__cfg [$($rest)*] { $($body)* });
    };
    (@__cfg [cfg($($condition:tt)*), $($rest:tt)*] { $($body:tt)* }) => {
        #[cfg($($condition)*)]
        $crate::bitflags!(@__cfg [$($rest)*] { $($body)* });
    };
    (@__cfg [cfg_attr($condition:meta, $($attrs:tt)*), $($rest:tt)*] { $($body:tt)* }) => {
        #[cfg($condition)]
        $crate::bitflags!(@__cfg [$($attrs)*, $($rest)*] { $($body)* });
        #[cfg(not($condition))]
        $crate::bitflags!(@__cfg [$($rest)*] { $($body)* });
    };
    (@__cfg [$other:meta, $($rest:tt)*] { $($body:tt)* }) => {
        $crate::bitflags!(@__cfg [$($rest)*] { $($body)* });
    };

    // The disabled flag at expression position contributes zero. It does not introduce local
    // bindings that could be resolved by the caller into patterns.
    (@__value [] { $value:expr }) => {
        $value
    };
    (@__value [, $($rest:tt)*] { $value:expr }) => {
        $crate::bitflags!(@__value [$($rest)*] { $value })
    };
    (@__value [cfg($($condition:tt)*), $($rest:tt)*] { $value:expr }) => {{
        #[cfg($($condition)*)]
        { $crate::bitflags!(@__value [$($rest)*] { $value }) }
        #[cfg(not($($condition)*))]
        { 0 }
    }};
    (@__value [cfg_attr($condition:meta, $($attrs:tt)*), $($rest:tt)*] { $value:expr }) => {{
        #[cfg($condition)]
        { $crate::bitflags!(@__value [$($attrs)*, $($rest)*] { $value }) }
        #[cfg(not($condition))]
        { $crate::bitflags!(@__value [$($rest)*] { $value }) }
    }};
    (@__value [$other:meta, $($rest:tt)*] { $value:expr }) => {
        $crate::bitflags!(@__value [$($rest)*] { $value })
    };
}
