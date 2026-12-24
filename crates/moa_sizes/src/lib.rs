//! Constants for the size of native integer powers of 2.
//!
//! After importing [`Sizes`], obtain the size of a specified type via paths such as `u64::SZ_4K`,
//! `usize::SZ_1M`, etc.
//! Generic code uses `T: Sizes` and `T::SZ_4K`.
//! Constants range from `SZ_1` to `SZ_128T`. K, M, G and T denote 2^10, 2^20, 2^30 and 2^40.
//!
//! Alignment primitives see `moa_align`.

#![no_std]

mod sealed {
    /// Limit the implementation of size constants to native integer types.
    pub trait Sealed {}
}

macro_rules! sizes {
    (@impl $ty:ty; { $($name:ident = $shift:literal;)+ }) => {
        impl sealed::Sealed for $ty {}

        impl Sizes for $ty {
            $(
                const $name: Self = match <$ty>::checked_pow(2, $shift) {
                    Some(value) => value,
                    None => panic!("size exceeds integer range"),
                };
            )+
        }
    };
    (@types $constants:tt; $($ty:ty),+ $(,)?) => {
        $(sizes!(@impl $ty; $constants);)+
    };
    ($($(#[$meta:meta])* $name:ident = $shift:literal;)+) => {
        /// Binary size constants for native integer types.
        ///
        /// Supports all signed and unsigned native integer types. External implementations of this
        /// trait are not allowed. Each constant's type is `Self`. A compile-time error occurs if
        /// the value exceeds the positive range of the type. For example, `u8::SZ_128` is valid,
        /// while `u8::SZ_256` and `i8::SZ_128` are not representable.
        pub trait Sizes: sealed::Sealed {
            $(
                $(#[$meta])*
                const $name: Self;
            )+
        }

        sizes!(@types { $($name = $shift;)+ };
            u8, u16, u32, u64, u128, usize, i8, i16, i32, i64, i128, isize);
    };
}

sizes! {
    /// 1 byte
    SZ_1 = 0;
    /// 2 bytes
    SZ_2 = 1;
    /// 4 bytes
    SZ_4 = 2;
    /// 8 bytes
    SZ_8 = 3;
    /// 16 bytes
    SZ_16 = 4;
    /// 32 bytes
    SZ_32 = 5;
    /// 64 bytes
    SZ_64 = 6;
    /// 128 bytes
    SZ_128 = 7;
    /// 256 bytes
    SZ_256 = 8;
    /// 512 bytes
    SZ_512 = 9;
    /// 1 KiB
    SZ_1K = 10;
    /// 2 KiB
    SZ_2K = 11;
    /// 4 KiB
    SZ_4K = 12;
    /// 8 KiB
    SZ_8K = 13;
    /// 16 KiB
    SZ_16K = 14;
    /// 32 KiB
    SZ_32K = 15;
    /// 64 KiB
    SZ_64K = 16;
    /// 128 KiB
    SZ_128K = 17;
    /// 256 KiB
    SZ_256K = 18;
    /// 512 KiB
    SZ_512K = 19;
    /// 1 MiB
    SZ_1M = 20;
    /// 2 MiB
    SZ_2M = 21;
    /// 4 MiB
    SZ_4M = 22;
    /// 8 MiB
    SZ_8M = 23;
    /// 16 MiB
    SZ_16M = 24;
    /// 32 MiB
    SZ_32M = 25;
    /// 64 MiB
    SZ_64M = 26;
    /// 128 MiB
    SZ_128M = 27;
    /// 256 MiB
    SZ_256M = 28;
    /// 512 MiB
    SZ_512M = 29;
    /// 1 GiB
    SZ_1G = 30;
    /// 2 GiB
    SZ_2G = 31;
    /// 4 GiB
    SZ_4G = 32;
    /// 8 GiB
    SZ_8G = 33;
    /// 16 GiB
    SZ_16G = 34;
    /// 32 GiB
    SZ_32G = 35;
    /// 64 GiB
    SZ_64G = 36;
    /// 128 GiB
    SZ_128G = 37;
    /// 256 GiB
    SZ_256G = 38;
    /// 512 GiB
    SZ_512G = 39;
    /// 1 TiB
    SZ_1T = 40;
    /// 2 TiB
    SZ_2T = 41;
    /// 4 TiB
    SZ_4T = 42;
    /// 8 TiB
    SZ_8T = 43;
    /// 16 TiB
    SZ_16T = 44;
    /// 32 TiB
    SZ_32T = 45;
    /// 64 TiB
    SZ_64T = 46;
    /// 128 TiB
    SZ_128T = 47;
}
