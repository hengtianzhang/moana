// SPDX-License-Identifier: Apache-2.0
//! 透明整数标志类型的声明宏。
//!
//! [`bitflags!`] 生成关联常量、位运算及对应的常量方法。
//! 每个值只保存一个底层整数，不分配内存；方法内联后直接执行整数位运算。
//! 在 release 构建中，这与手写位运算具有相同的实现形式。
//!
//! # 声明
//!
//! 使用 `pub struct Flags: u64 { const READ = 1; const WRITE = 2; }` 声明标志，
//! 按需附加 `#[derive(Clone, Copy, Debug, PartialEq, Eq)]` 等属性。
//! 组合常量用底层整数表达，例如 `const RW = Self::READ.value() | Self::WRITE.value();`。
//!
//! # 转换与未知位
//!
//! - `value` 返回完整整数。
//! - `from` 从整数构造，原样保留未知位。
//! - `try_from` 检查已知位范围，包含未知位时返回 `None`。
//! - `from_truncated` 从整数构造，丢弃未知位。
//!
//! `empty` 返回空集，`all` 返回所有已声明位的并集，`is_all` 只检查已声明的位。
//! `contains` 检查包含关系，`intersects` 检查是否存在交集，`is_empty` 检查完整整数是否为零。
//!
//! # 位运算
//!
//! `|`、`&`、`^`、`-`、`!` 分别对应以下常量方法：
//! `union`、`intersection`、`symmetric_difference`、`difference`、`complement`。
//! 除 `!` 外还提供相应的赋值运算符；原地修改使用 `insert`、`remove`、`toggle` 和 `set`。
//!
//! 普通集合运算保留参与运算的未知位，补集 `!` 与 `complement` 则截断到已声明的位。
//! 因此 `flags & !mask` 会清除未知位；只清除指定掩码应使用 `flags - mask` 或 `remove`。

#![no_std]
// 声明宏为参数名提供完全卫生的绑定，避免解析成调用方的同名常量。
#![feature(decl_macro)]

// 宏展开用两段 $crate 路径定位标准库项，避免局部导入遮蔽调用方的类型名。
#[doc(hidden)]
pub use core::ops::{
    BitAnd as __BitAnd, BitAndAssign as __BitAndAssign, BitOr as __BitOr,
    BitOrAssign as __BitOrAssign, BitXor as __BitXor, BitXorAssign as __BitXorAssign, Not as __Not,
    Sub as __Sub, SubAssign as __SubAssign,
};
#[doc(hidden)]
pub use core::option::Option as __Option;

// 只传递绑定标识符，方法名和调用方表达式保留原有的解析上下文。
#[doc(hidden)]
pub macro __with_bindings($callback:path, [$($args:tt)*]) {
    $callback!($($args)* [bits other rhs value]);
}

/// 定义一个或多个透明的整数标志类型。
///
/// 语法为 `struct Name: Integer { const FLAG = expression; ... }`，
/// 类型及标志均可带属性，支持 `cfg` 和嵌套的 `cfg_attr`。
/// 禁用的标志不参与已知位掩码，也不会求值其表达式。
///
/// 派生由调用方显式声明，宏不自动添加 `Copy`、`Debug` 等 trait。
/// 生成的方法都可在常量上下文使用，运算符用于普通表达式。
/// 完整的方法与未知位规则见 crate 文档。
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
        // 方法名在进入完全卫生的内部宏前捕获，保留调用方可见的名字。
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

                    // 已知位掩码在编译期求值，供方法和运算符共用。
                    const __MOA_ALL: $T = 0 $(|
                        $crate::bitflags!(@__value [$($($inner)*,)*] { $value })
                    )*;

                    /// 空集（所有位清零）。
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_empty() -> Self {
                        Self(0)
                    }

                    /// 所有已声明 flag 的并集。
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_all() -> Self {
                        Self(Self::__MOA_ALL)
                    }

                    /// 取底层整型位值。
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_value(self) -> $T {
                        self.0
                    }

                    /// 从整型构造；若含未知位返回 `None`。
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

                    /// 从整型构造，丢弃未知位。
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_from_truncated($bits: $T) -> Self {
                        Self($bits & Self::__MOA_ALL)
                    }

                    /// 从整型构造，原样保留所有位（含未知位）。
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_from($bits: $T) -> Self {
                        Self($bits)
                    }

                    /// 是否为空集。
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_is_empty(self) -> bool {
                        self.0 == 0
                    }

                    /// 是否包含全部已声明的位；未知位不影响结果。
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_is_all(self) -> bool {
                        self.0 & Self::__MOA_ALL == Self::__MOA_ALL
                    }

                    /// 是否包含 `other` 的全部位。
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_contains(self, $other: Self) -> bool {
                        self.0 & $other.0 == $other.0
                    }

                    /// 是否与 `other` 有任一交集位。
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_intersects(self, $other: Self) -> bool {
                        self.0 & $other.0 != 0
                    }

                    /// 并集（`self | other`）。
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_union(self, $other: Self) -> Self {
                        Self(self.0 | $other.0)
                    }

                    /// 交集（`self & other`）。
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_intersection(self, $other: Self) -> Self {
                        Self(self.0 & $other.0)
                    }

                    /// 差集（`self - other`，即 `self & !other.value()`），保留 `self` 的未知位。
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_difference(self, $other: Self) -> Self {
                        Self(self.0 & !$other.0)
                    }

                    /// 对称差（`self ^ other`），未知位按普通位参与运算。
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_symmetric_difference(self, $other: Self) -> Self {
                        Self(self.0 ^ $other.0)
                    }

                    /// 补集（`!self`），结果截断到已声明的位。
                    #[inline(always)]
                    #[must_use]
                    pub const fn $fn_complement(self) -> Self {
                        Self(!self.0 & Self::__MOA_ALL)
                    }

                    /// 原地置入 `other` 的位。
                    #[inline(always)]
                    pub const fn $fn_insert(&mut self, $other: Self) {
                        self.0 |= $other.0;
                    }

                    /// 原地清除 `other` 的位。
                    #[inline(always)]
                    pub const fn $fn_remove(&mut self, $other: Self) {
                        self.0 &= !$other.0;
                    }

                    /// 原地翻转 `other` 的位。
                    #[inline(always)]
                    pub const fn $fn_toggle(&mut self, $other: Self) {
                        self.0 ^= $other.0;
                    }

                    /// 按 `value` 置位或清位。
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

    // 仅把条件属性应用于整组展开；derive、repr、doc 等仍留在原声明上。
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

    // 表达式位置的禁用标志贡献零；不引入可能被调用方常量解析为模式的局部绑定。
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
