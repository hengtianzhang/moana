//! Macro declarations for newtype wrapper types and integer discriminant enum values.
//!
//! [`repr_enum!`] generates enums with `#[repr]`, along with `COUNT`, `ALL`, `try_from`, `from`,
//! and `value` methods, suitable for ABI numbering and opcode types, supporting either per-item
//! assignment or automatically incremented numbering at fixed intervals.
//! Discriminant values, conversions, and enum list are generated from the same declaration.
//! [`newtype!`] generates transparent wrapper types along with construction and reading methods,
//! providing semantic typing for raw values.

#![no_std]
// Declares a macro to provide hygienic parameter names, avoiding parsing into the
// caller's named constants.
#![feature(decl_macro)]

#[doc(hidden)]
pub use core::option::Option as __Option;

// Pass only the bound identifier. Parsing and generation are handled by the
// respective declaration macros.
#[doc(hidden)]
pub macro __with_binding($callback:path, [$($args:tt)*]) {
    $callback!($($args)* [value]);
}

/// Define a `#[repr]` enum with an integer discriminant, generating conversions between the enum
/// and the underlying integer.
///
/// When step is not specified, the syntax is `$vis enum Name: repr { Variant = literal, ... }`, and
/// each variant must be explicitly assigned. For auto-numbering, use the following form, where
/// variants are only given names:
///
/// - `enum Name: repr, start = 0, step = 2 { A, B, C, }` assigns `0`, `2` and `4` in order.
/// - `enum Name: repr, start = -1, step = -1 { A, B, C, }` assigns `-1`, `-2` and `-3` in order.
///
/// `start` and `step` must both be specified. Negative step lengths are also supported for unsigned
/// underlying types. The initial value and step magnitude must be representable by the underlying
/// type. The step must not be zero. Index overflow is reported at compile time. Auto-numbering is
/// generated in declaration order and reassignment of individual variants is not allowed.
///
/// Both formulations generate the following content:
///
/// - Enum: adds `#[repr(repr)]` and `Clone`, `Copy`, `Debug`, `PartialEq`, `Eq`, `Hash`. Callers
///   can append additional derivations via attributes.
/// - `COUNT` is the number of declared variants, with index ranges determined by the respective
///   enum declarations.
/// - `ALL`: List all variants in declaration order.
/// - `try_from`: Decodes the declared discriminant value. Returns `None` for unknown values.
/// - `from`: Constructs an enum from a discriminant value. A panic is triggered for unknown values.
/// - `value`: Returns the discriminant value of the variant.
///
/// All three methods are safe `const fn` and can be called in constant context.
///
/// Manual discriminants, start values, and step sizes must be integer literals, possibly negative,
/// and duplicate values are rejected by the compiler.
/// At least one variant must be declared, each followed by a comma. The macro does not support
/// conditional compilation attributes. For conditional compilation of a declaration, place the
/// condition in the macro invocation or at the outer module level.
#[macro_export]
macro_rules! repr_enum {
    (@count $($variant:ident)+) => {
        0 $(+ $crate::repr_enum!(@one $variant))+
    };
    (@one $variant:ident) => { 1 };
    (@constructors $vis:vis $try_constructor:ident, $constructor:ident, $repr:ident;
     [$($variant:ident)+] [$binding:ident]) => {
        /// Decode the declared discriminant value. Return `None` for unknown values.
        // Inline decision is left to the compiler, avoiding forced expansion of large lookup tables
        // at every call site.
        #[inline]
        $vis const fn $try_constructor($binding: $repr) -> $crate::__Option<Self> {
            use $crate::__Option;

            match $binding {
                $(_ if $binding == Self::$variant as $repr => __Option::Some(Self::$variant),)+
                _ => __Option::None,
            }
        }

        /// Construct an enumeration from a discriminant value.
        ///
        /// # Panics
        ///
        /// Panics when input is not any of the declared discriminant values.
        #[inline]
        $vis const fn $constructor($binding: $repr) -> Self {
            use $crate::__Option;

            match Self::$try_constructor($binding) {
                __Option::Some($binding) => $binding,
                __Option::None => ::core::panic!("invalid enum discriminant"),
            }
        }
    };
    (@auto [$(#[$meta:meta])* $vis:vis enum $name:ident: $repr:ident]
     [$start:literal; $operator:tt $step:literal] {
        $(#[$first_meta:meta])* $first:ident, $($rest:tt)*
    }) => {
        $crate::repr_enum!(@next
            [$(#[$meta])* $vis enum $name: $repr]
            [$name: $repr; $operator $step]
            [$(#[$first_meta])* $first = $start,] $first; $($rest)*);

        const _: () = {
            const STEP: $repr = $step;
            ::core::assert!(STEP > 0, "enum step magnitude must be positive");
        };
    };
    (@next [$($header:tt)*] [$name:ident: $repr:ident; $operator:tt $step:literal]
     [$($assigned:tt)*] $previous:ident;) => {
        $crate::repr_enum!(@emit $($header)* { $($assigned)* });
    };
    (@next [$($header:tt)*] [$name:ident: $repr:ident; $operator:tt $step:literal]
     [$($assigned:tt)*] $previous:ident;
     $(#[$meta:meta])* $variant:ident, $($rest:tt)*) => {
        $crate::repr_enum!(@next [$($header)*] [$name: $repr; $operator $step]
            [$($assigned)* $(#[$meta])* $variant = ($name::$previous as $repr) $operator $step,]
            $variant; $($rest)*);
    };
    ($(#[$meta:meta])* $vis:vis enum $name:ident: $repr:ident,
     start = $start:literal, step = - $step:literal { $($variants:tt)* }) => {
        $crate::repr_enum!(@auto [$(#[$meta])* $vis enum $name: $repr]
            [$start; - $step] { $($variants)* });
    };
    ($(#[$meta:meta])* $vis:vis enum $name:ident: $repr:ident,
     start = $start:literal, step = $step:literal { $($variants:tt)* }) => {
        $crate::repr_enum!(@auto [$(#[$meta])* $vis enum $name: $repr]
            [$start; + $step] { $($variants)* });
    };
    ($(#[$meta:meta])* $vis:vis enum $name:ident: $repr:ident {
        $($(#[$variant_meta:meta])* $variant:ident = $value:literal,)+
    }) => {
        $crate::repr_enum!(@emit $(#[$meta])* $vis enum $name: $repr {
            $($(#[$variant_meta])* $variant = $value,)+
        });
    };
    (@emit $(#[$meta:meta])* $vis:vis enum $name:ident: $repr:ident {
        $($(#[$variant_meta:meta])* $variant:ident = $value:expr,)+
    }) => {
        $(#[$meta])*
        #[repr($repr)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        $vis enum $name {
            $($(#[$variant_meta])* $variant = $value,)+
        }

        impl $name {
            /// Number of declared variants.
            $vis const COUNT: usize = $crate::repr_enum!(@count $($variant)+);

            /// List all variants in declaration order.
            $vis const ALL: [Self; Self::COUNT] = [$(Self::$variant,)+];

            // The method name is captured before entering the hygienic internal macro, preserving
            // the name visible to the caller.
            $crate::__with_binding!($crate::repr_enum,
                [@constructors $vis try_from, from, $repr; [$($variant)+]]);

            /// Returns the discriminant value of the variant.
            #[inline(always)]
            $vis const fn value(self) -> $repr {
                self as $repr
            }
        }
    };
}

/// Define a transparent newtype wrapper type, generating common derivations and constant
/// constructors, as well as read methods.
///
/// Syntax is `$vis struct Name(Inner);`. Type annotated with `#[repr(transparent)]`, and derives
/// for `Clone`, `Copy`, `Debug`, `PartialEq`, `Eq`, `Hash`, `PartialOrd`, `Ord`.
/// Directly declare generation `from`, preserve the original value passed in.
/// Integers can be declared with a value range using `$vis struct Name(Inner), range = Min..=Max;`.
/// This approach generates a `try_from`, returning `None` on overflow.
/// The constructor and `value` are both safe `const fn`s with the same visibility and type.
///
/// The caller can add attributes to a type. The macro does not support conditional compilation
/// attributes. To achieve conditional compilation, place the condition in the macro invocation or
/// in the outer module.
#[macro_export]
macro_rules! newtype {
    (
        $(#[$meta:meta])* $vis:vis struct $name:ident($inner:ty)
        $(, range = $min:literal ..= $max:literal)?;
    ) => {
        $(#[$meta])*
        #[repr(transparent)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        $vis struct $name($inner);

        impl $name {
            // The constructor name is captured before entering hygiene binding,
            // allowing the caller to access it.
            $crate::__with_binding!($crate::newtype,
                [@constructor $vis, $inner, from, try_from $(, $min, $max)?;]);

            /// Get the raw value.
            #[inline(always)]
            $vis const fn value(self) -> $inner {
                self.0
            }
        }
    };
    (@constructor $vis:vis, $inner:ty, $from:ident, $try_from:ident; [$value:ident]) => {
        /// Construct from raw value, without content validation.
        #[inline(always)]
        $vis const fn $from($value: $inner) -> Self {
            Self($value)
        }
    };
    (
        @constructor $vis:vis, $inner:ty, $from:ident, $try_from:ident,
        $min:literal, $max:literal; [$value:ident]
    ) => {
        /// Construct a value within the range. Return `None` on overflow.
        #[inline(always)]
        $vis const fn $try_from($value: $inner) -> $crate::__Option<Self> {
            use $crate::__Option;

            match $value {
                $min..=$max => __Option::Some(Self($value)),
                _ => __Option::None,
            }
        }
    };
}
