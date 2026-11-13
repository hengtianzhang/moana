//! 校验 `SZ_*` 常量等于其十进制字节数（黑盒，仅经公开 API）。

const KIB: usize = 1024;
const MIB: usize = KIB * 1024;
const GIB: usize = MIB * 1024;
const TIB: usize = GIB * 1024;

#[test]
fn bytes() {
    assert_eq!(moa_sizes::SZ_1, 1);
    assert_eq!(moa_sizes::SZ_2, 2);
    assert_eq!(moa_sizes::SZ_4, 4);
    assert_eq!(moa_sizes::SZ_8, 8);
    assert_eq!(moa_sizes::SZ_16, 16);
    assert_eq!(moa_sizes::SZ_32, 32);
    assert_eq!(moa_sizes::SZ_64, 64);
    assert_eq!(moa_sizes::SZ_128, 128);
    assert_eq!(moa_sizes::SZ_256, 256);
    assert_eq!(moa_sizes::SZ_512, 512);
}

#[test]
fn kibibytes() {
    assert_eq!(moa_sizes::SZ_1K, KIB);
    assert_eq!(moa_sizes::SZ_2K, 2 * KIB);
    assert_eq!(moa_sizes::SZ_4K, 4 * KIB);
    assert_eq!(moa_sizes::SZ_8K, 8 * KIB);
    assert_eq!(moa_sizes::SZ_16K, 16 * KIB);
    assert_eq!(moa_sizes::SZ_32K, 32 * KIB);
    assert_eq!(moa_sizes::SZ_64K, 64 * KIB);
    assert_eq!(moa_sizes::SZ_128K, 128 * KIB);
    assert_eq!(moa_sizes::SZ_256K, 256 * KIB);
    assert_eq!(moa_sizes::SZ_512K, 512 * KIB);
}

#[test]
fn mebibytes() {
    assert_eq!(moa_sizes::SZ_1M, MIB);
    assert_eq!(moa_sizes::SZ_2M, 2 * MIB);
    assert_eq!(moa_sizes::SZ_4M, 4 * MIB);
    assert_eq!(moa_sizes::SZ_8M, 8 * MIB);
    assert_eq!(moa_sizes::SZ_16M, 16 * MIB);
    assert_eq!(moa_sizes::SZ_32M, 32 * MIB);
    assert_eq!(moa_sizes::SZ_64M, 64 * MIB);
    assert_eq!(moa_sizes::SZ_128M, 128 * MIB);
    assert_eq!(moa_sizes::SZ_256M, 256 * MIB);
    assert_eq!(moa_sizes::SZ_512M, 512 * MIB);
}

#[test]
fn gibibytes() {
    assert_eq!(moa_sizes::SZ_1G, GIB);
    assert_eq!(moa_sizes::SZ_2G, 2 * GIB);
    assert_eq!(moa_sizes::SZ_4G, 4 * GIB);
    assert_eq!(moa_sizes::SZ_8G, 8 * GIB);
    assert_eq!(moa_sizes::SZ_16G, 16 * GIB);
    assert_eq!(moa_sizes::SZ_32G, 32 * GIB);
    assert_eq!(moa_sizes::SZ_64G, 64 * GIB);
    assert_eq!(moa_sizes::SZ_128G, 128 * GIB);
    assert_eq!(moa_sizes::SZ_256G, 256 * GIB);
    assert_eq!(moa_sizes::SZ_512G, 512 * GIB);
}

#[test]
fn tebibytes() {
    assert_eq!(moa_sizes::SZ_1T, TIB);
    assert_eq!(moa_sizes::SZ_2T, 2 * TIB);
    assert_eq!(moa_sizes::SZ_4T, 4 * TIB);
    assert_eq!(moa_sizes::SZ_8T, 8 * TIB);
    assert_eq!(moa_sizes::SZ_16T, 16 * TIB);
    assert_eq!(moa_sizes::SZ_32T, 32 * TIB);
    assert_eq!(moa_sizes::SZ_64T, 64 * TIB);
    assert_eq!(moa_sizes::SZ_128T, 128 * TIB);
}
