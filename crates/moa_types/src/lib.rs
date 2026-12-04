//! newtype 包装类型与整数判别值枚举的声明宏。
//!
//! [`repr_enum!`] 生成带 `#[repr]` 的枚举，以及 `COUNT`、`ALL`、`try_from`、`from` 和 `value`，
//! 用于 ABI 编号和操作码等类型，支持逐项赋值或按固定步长自动编号。
//! 判别值、转换和枚举列表由同一份声明生成。
//! [`newtype!`] 生成透明包装类型及构造和读取方法，用于为原始值提供语义类型。

#![no_std]
// 声明宏为参数名提供完全卫生的绑定，避免解析成调用方的同名常量。
#![feature(decl_macro)]

#[doc(hidden)]
pub use core::option::Option as __Option;

// 只传递绑定标识符，解析与生成由各声明宏完成。
#[doc(hidden)]
pub macro __with_binding($callback:path, [$($args:tt)*]) {
    $callback!($($args)* [value]);
}

/// 定义带整数判别值的 `#[repr]` 枚举，生成与底层整数之间的转换。
///
/// 不指定步进时，语法为 `$vis enum Name: repr { Variant = literal, ... }`，
/// 每个变体都必须显式赋值。自动编号时使用以下形式，变体只写名称：
///
/// - `enum Name: repr, start = 0, step = 2 { A, B, C, }`：依次编号为 `0`、`2`、`4`。
/// - `enum Name: repr, start = -1, step = -1 { A, B, C, }`：依次编号为 `-1`、`-2`、`-3`。
///
/// `start` 和 `step` 必须同时指定；负步长也适用于无符号底层类型。
/// 起始值和步长幅度须能用底层类型表示，步长不能为零，编号溢出在编译期报错。
/// 自动编号按声明顺序生成，不允许为其中个别变体重新赋值。
///
/// 两种写法均生成以下内容：
///
/// - 枚举：附加 `#[repr(repr)]` 和 `Clone`、`Copy`、`Debug`、`PartialEq`、`Eq`、`Hash`，
///   调用方可以通过属性追加其他派生。
/// - `COUNT` 为已声明的变体数量，编号范围由各枚举声明决定。
/// - `ALL`：按声明顺序列出全部变体。
/// - `try_from`：解码已声明的判别值，未知值返回 `None`。
/// - `from`：从判别值构造枚举，未知值触发 panic。
/// - `value`：返回变体的判别值。
///
/// 三个方法均为安全的 `const fn`，可以在常量上下文调用。
///
/// 手写判别值、起始值和步长必须是整数字面量，可以带负号，重复值由编译器拒绝。
/// 至少声明一个变体，每个变体后须带逗号。宏内不支持条件编译属性，
/// 如需条件编译整个声明，应把条件放在宏调用或外围模块上。
#[macro_export]
macro_rules! repr_enum {
    (@count $($variant:ident)+) => {
        0 $(+ $crate::repr_enum!(@one $variant))+
    };
    (@one $variant:ident) => { 1 };
    (@constructors $vis:vis $try_constructor:ident, $constructor:ident, $repr:ident;
     [$($variant:ident)+] [$binding:ident]) => {
        /// 解码已声明的判别值；未知值返回 `None`。
        // 由编译器决定是否内联，避免在每个调用点强制展开较大的匹配表。
        #[inline]
        $vis const fn $try_constructor($binding: $repr) -> $crate::__Option<Self> {
            use $crate::__Option;

            match $binding {
                $(_ if $binding == Self::$variant as $repr => __Option::Some(Self::$variant),)+
                _ => __Option::None,
            }
        }

        /// 从判别值构造枚举。
        ///
        /// # Panics
        ///
        /// 输入不是任何已声明的判别值时触发 panic。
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
            /// 已声明的变体数量。
            $vis const COUNT: usize = $crate::repr_enum!(@count $($variant)+);

            /// 按声明顺序列出全部变体。
            $vis const ALL: [Self; Self::COUNT] = [$(Self::$variant,)+];

            // 方法名在进入完全卫生的内部宏前捕获，保留调用方可见的名字。
            $crate::__with_binding!($crate::repr_enum,
                [@constructors $vis try_from, from, $repr; [$($variant)+]]);

            /// 返回变体的判别值。
            #[inline(always)]
            $vis const fn value(self) -> $repr {
                self as $repr
            }
        }
    };
}

/// 定义透明 newtype 包装类型，生成常用派生及常量构造、读取方法。
///
/// 语法为 `$vis struct Name(Inner);`。类型附加 `#[repr(transparent)]`，
/// 以及 `Clone`、`Copy`、`Debug`、`PartialEq`、`Eq`、`Hash`、`PartialOrd`、`Ord` 派生。
/// 直接声明生成 `from`，保留传入的原始值。
/// 整数可使用 `$vis struct Name(Inner), range = Min..=Max;` 声明取值范围。
/// 此写法生成 `try_from`，越界时返回 `None`。
/// 构造函数和 `value` 均为安全的 `const fn`，可见性与类型相同。
///
/// 调用方可以给类型追加属性。宏内不支持条件编译属性，
/// 如需条件编译整个声明，应把条件放在宏调用或外围模块上。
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
            // 构造函数名在进入卫生绑定前捕获，使调用方可以访问。
            $crate::__with_binding!($crate::newtype,
                [@constructor $vis, $inner, from, try_from $(, $min, $max)?;]);

            /// 获取原始值。
            #[inline(always)]
            $vis const fn value(self) -> $inner {
                self.0
            }
        }
    };
    (@constructor $vis:vis, $inner:ty, $from:ident, $try_from:ident; [$value:ident]) => {
        /// 从原始值构造，不校验内容。
        #[inline(always)]
        $vis const fn $from($value: $inner) -> Self {
            Self($value)
        }
    };
    (
        @constructor $vis:vis, $inner:ty, $from:ident, $try_from:ident,
        $min:literal, $max:literal; [$value:ident]
    ) => {
        /// 构造范围内的值，越界时返回 `None`。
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
