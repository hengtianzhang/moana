//! 缓存维护参数的编译期校验。

use moa_sizes::Sizes;

/// 缓存维护步长须为 4 字节至 128 KiB 之间的 2 的幂。
pub const fn valid_cache_step(bytes: u32) -> bool {
    bytes.is_power_of_two() && bytes >= u32::SZ_4 && bytes <= u32::SZ_128K
}
