//! MMIO 寄存器访问原语。
//!
//! 名称中的 `b`、`w`、`l`、`q` 分别表示 8、16、32、64 位寄存器。
//!
//! [`readl_relaxed`] 等 relaxed 接口只发出易失访问，设备访问顺序取决于内存属性。
//! [`readl`] 和 [`writel`] 等带屏障的接口在读后或写前排序访问，仅支持 `AArch64` 裸机。
//! 设备命令完成、DMA 缓存维护和线程互斥须按设备协议另行处理。
//!
//! 访问采用目标原生字节序。调用方须建立有效的 MMIO 映射，并遵守设备支持的访问宽度。
//! 一次 64 位易失访问可能对应多个设备事务。

#![no_std]

use moa_barrier::{after_mmio_read, before_mmio_write};

/// 为某一访问宽度生成 4 个访问器，包括裸 volatile 的 `{read,write}_relaxed`，
/// 以及带 I/O 屏障的 `{read,write}`。
macro_rules! mmio_accessors {
    ($ty:ty, $bits:literal, $read_relaxed:ident, $write_relaxed:ident, $read:ident, $write:ident) => {
        #[doc = concat!($bits, " 位 MMIO 写（relaxed，无屏障）。顺序仅由该地址物理区的内存类型 / PMA 保证；")]
        #[doc = "若需相对普通内存或在弱序 I/O 上排序，请改用带屏障版本。"]
        #[doc = ""]
        #[doc = "# Safety"]
        #[doc = "`base` 必须是已映射、对本访问宽度对齐且可写的 MMIO 地址，并在本次访问期间保持有效。"]
        #[doc = "设备和平台须支持本访问宽度；访问不得触发异常，设备副作用不得破坏 Rust 内存安全。"]
        #[inline(always)]
        pub unsafe fn $write_relaxed(base: usize, val: $ty) {
            let reg = base as *mut $ty;
            // SAFETY: 调用方保证 base 为已映射、按本宽度对齐的有效 MMIO 地址。
            unsafe {
                reg.write_volatile(val);
            }
        }

        #[doc = concat!($bits, " 位 MMIO 读（relaxed，无屏障）。顺序说明同对应的 `*_relaxed` 写。")]
        #[doc = ""]
        #[doc = "# Safety"]
        #[doc = "`base` 必须是已映射、对本访问宽度对齐且可读的 MMIO 地址，并在本次访问期间保持有效。"]
        #[doc = "设备和平台须支持本访问宽度；访问不得触发异常，设备副作用不得破坏 Rust 内存安全。"]
        #[inline(always)]
        pub unsafe fn $read_relaxed(base: usize) -> $ty {
            let reg = base as *const $ty;
            // SAFETY: 调用方保证 base 为已映射、按本宽度对齐的有效 MMIO 地址。
            unsafe { reg.read_volatile() }
        }

        #[doc = concat!("带屏障的 ", $bits, " 位 MMIO 写，写前调用 [`before_mmio_write`]。")]
        #[doc = "在 Outer Shareable 域内排序此前的写与该寄存器写，不保证设备命令完成或刷新非一致性 DMA 缓存。"]
        #[doc = ""]
        #[doc = "# Panics"]
        #[doc = "在非 `AArch64` 裸机目标上调用时 panic。"]
        #[doc = ""]
        #[doc = "# Safety"]
        #[doc = "`base` 必须是已映射、对本访问宽度对齐且可写的 MMIO 地址，并在本次访问期间保持有效。"]
        #[doc = "设备和平台须支持本访问宽度；访问不得触发异常，设备副作用不得破坏 Rust 内存安全。"]
        #[inline(always)]
        pub unsafe fn $write(base: usize, val: $ty) {
            before_mmio_write();
            // SAFETY: 由本函数的调用方保证地址有效性与对齐。
            unsafe { $write_relaxed(base, val) };
        }

        #[doc = concat!("带屏障的 ", $bits, " 位 MMIO 读，读后以寄存器值调用 [`after_mmio_read`]。")]
        #[doc = "在 Outer Shareable 域内排序该寄存器读与后续读写。"]
        #[doc = "读后延时还须在读取计时器之前执行上下文同步。"]
        #[doc = ""]
        #[doc = "# Panics"]
        #[doc = "在非 `AArch64` 裸机目标上，完成寄存器读取后 panic。"]
        #[doc = ""]
        #[doc = "# Safety"]
        #[doc = "`base` 必须是已映射、对本访问宽度对齐且可读的 MMIO 地址，并在本次访问期间保持有效。"]
        #[doc = "设备和平台须支持本访问宽度；访问不得触发异常，设备副作用不得破坏 Rust 内存安全。"]
        #[inline(always)]
        pub unsafe fn $read(base: usize) -> $ty {
            // SAFETY: 由本函数的调用方保证地址有效性与对齐。
            let val = unsafe { $read_relaxed(base) };
            after_mmio_read(u64::from(val));
            val
        }
    };
}

mmio_accessors!(u8, "8", readb_relaxed, writeb_relaxed, readb, writeb);
mmio_accessors!(u16, "16", readw_relaxed, writew_relaxed, readw, writew);
mmio_accessors!(u32, "32", readl_relaxed, writel_relaxed, readl, writel);
mmio_accessors!(u64, "64", readq_relaxed, writeq_relaxed, readq, writeq);
