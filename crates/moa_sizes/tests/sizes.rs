//! Validate the byte size, integer type, and constant context compatibility.

use moa_sizes::Sizes;

const KIB: u64 = 1024;
const MIB: u64 = KIB * 1024;
const GIB: u64 = MIB * 1024;
const TIB: u64 = GIB * 1024;

const fn cache_line<T: Sizes>() -> T {
    T::SZ_64
}

#[test]
fn bytes() {
    assert_eq!(u64::SZ_1, 1);
    assert_eq!(u64::SZ_2, 2);
    assert_eq!(u64::SZ_4, 4);
    assert_eq!(u64::SZ_8, 8);
    assert_eq!(u64::SZ_16, 16);
    assert_eq!(u64::SZ_32, 32);
    assert_eq!(u64::SZ_64, 64);
    assert_eq!(u64::SZ_128, 128);
    assert_eq!(u64::SZ_256, 256);
    assert_eq!(u64::SZ_512, 512);
}

#[test]
fn kibibytes() {
    assert_eq!(u64::SZ_1K, KIB);
    assert_eq!(u64::SZ_2K, 2 * KIB);
    assert_eq!(u64::SZ_4K, 4 * KIB);
    assert_eq!(u64::SZ_8K, 8 * KIB);
    assert_eq!(u64::SZ_16K, 16 * KIB);
    assert_eq!(u64::SZ_32K, 32 * KIB);
    assert_eq!(u64::SZ_64K, 64 * KIB);
    assert_eq!(u64::SZ_128K, 128 * KIB);
    assert_eq!(u64::SZ_256K, 256 * KIB);
    assert_eq!(u64::SZ_512K, 512 * KIB);
}

#[test]
fn mebibytes() {
    assert_eq!(u64::SZ_1M, MIB);
    assert_eq!(u64::SZ_2M, 2 * MIB);
    assert_eq!(u64::SZ_4M, 4 * MIB);
    assert_eq!(u64::SZ_8M, 8 * MIB);
    assert_eq!(u64::SZ_16M, 16 * MIB);
    assert_eq!(u64::SZ_32M, 32 * MIB);
    assert_eq!(u64::SZ_64M, 64 * MIB);
    assert_eq!(u64::SZ_128M, 128 * MIB);
    assert_eq!(u64::SZ_256M, 256 * MIB);
    assert_eq!(u64::SZ_512M, 512 * MIB);
}

#[test]
fn gibibytes() {
    assert_eq!(u64::SZ_1G, GIB);
    assert_eq!(u64::SZ_2G, 2 * GIB);
    assert_eq!(u64::SZ_4G, 4 * GIB);
    assert_eq!(u64::SZ_8G, 8 * GIB);
    assert_eq!(u64::SZ_16G, 16 * GIB);
    assert_eq!(u64::SZ_32G, 32 * GIB);
    assert_eq!(u64::SZ_64G, 64 * GIB);
    assert_eq!(u64::SZ_128G, 128 * GIB);
    assert_eq!(u64::SZ_256G, 256 * GIB);
    assert_eq!(u64::SZ_512G, 512 * GIB);
}

#[test]
fn tebibytes() {
    assert_eq!(u64::SZ_1T, TIB);
    assert_eq!(u64::SZ_2T, 2 * TIB);
    assert_eq!(u64::SZ_4T, 4 * TIB);
    assert_eq!(u64::SZ_8T, 8 * TIB);
    assert_eq!(u64::SZ_16T, 16 * TIB);
    assert_eq!(u64::SZ_32T, 32 * TIB);
    assert_eq!(u64::SZ_64T, 64 * TIB);
    assert_eq!(u64::SZ_128T, 128 * TIB);
}

#[test]
fn all_primitive_integer_types_support_generic_sizes() {
    macro_rules! check_types {
        ($($ty:ty),+ $(,)?) => {$(
            assert_eq!(cache_line::<$ty>(), 64);
            assert_eq!(<$ty>::SZ_1, 1);
        )+};
    }

    check_types!(u8, u16, u32, u64, u128, usize, i8, i16, i32, i64, i128, isize);
}

#[test]
fn integer_boundaries_preserve_positive_values() {
    assert_eq!(u8::SZ_128, 128);
    assert_eq!(i8::SZ_64, 64);
    assert_eq!(u16::SZ_32K, 32768);
    assert_eq!(i16::SZ_16K, 16384);
    assert_eq!(u32::SZ_2G, 2_147_483_648);
    assert_eq!(i32::SZ_1G, 1_073_741_824);
    assert_eq!(i64::SZ_128T, 140_737_488_355_328);
    assert_eq!(u128::SZ_128T, 140_737_488_355_328);
    assert_eq!(i128::SZ_128T, 140_737_488_355_328);
}

#[test]
fn sizes_work_in_const_arithmetic_and_array_lengths() {
    const GENERIC: u16 = cache_line();
    const SIGNED: i16 = cache_line();
    const RATIO: u64 = u64::SZ_128T / u64::SZ_1T;
    const ADDRESS: u64 = 0x4000_0000 + u64::SZ_512K;
    const BUFFER: [u8; usize::SZ_4] = [0; 4];

    assert_eq!(GENERIC, 64);
    assert_eq!(SIGNED, 64);
    assert_eq!(RATIO, 128);
    assert_eq!(ADDRESS, 0x4008_0000);
    assert_eq!(BUFFER, [0; 4]);
}
