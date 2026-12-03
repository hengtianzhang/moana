//! MMIO 寄存器访问原语
//!
//! 提供 8/16/32/64 位 MMIO 读写，命名沿用 Linux 约定（`b`=8、`w`=16、`l`=32、`q`=64）。
//! 内核与用户态驱动均可复用。每个宽度有两档访问器：
//!
//! - `*_relaxed`（如 [`readl_relaxed`]）：裸 volatile，**不发任何屏障**。
//!   访问间的顺序仅由该物理区的内存类型或 PMA 保证。
//!   例如，`AArch64` 的 `Device-nGnRE` 保证对同一外设的寄存器访问不重排。
//!   适合连续操作同一外设、且不涉及跨普通内存排序的场景。
//! - 带屏障版（如 [`readl`] / [`writel`]）：读后或写前插入 [`moa_barrier`] 的 I/O 屏障，
//!   在屏障覆盖的共享域内排序相应访问；不保证设备已完成命令，也不代替 DMA 缓存维护。
//!   目前仅支持 `AArch64`，其他架构调用带屏障版会 panic。
//!
//! 访问使用目标原生字节序，不做大小端转换。设备和平台必须支持所选访问宽度，
//! 尤其不能假定所有平台的 64 位 volatile 访问都对应单次不可分割的设备事务。
//! volatile 和 I/O 屏障均不提供线程互斥。
//!
//! `base` 必须是当前执行态下已映射、按访问宽度对齐的有效 MMIO 虚地址；
//! 用户态调用前须取得设备访问权限并建立映射。本 crate 不负责授权、映射或 IRQ 管理。
//! 访问器不分配内存、没有轮询循环；访问与屏障延迟仍取决于设备和互连。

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
        #[doc = "在非 `AArch64` 架构上调用时 panic。"]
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
        #[doc = "在 Outer Shareable 域内排序该寄存器读与后续读、写，并保证读后延时在读返回后才开始计时；"]
        #[doc = "不保证设备命令完成。"]
        #[doc = ""]
        #[doc = "# Panics"]
        #[doc = "在非 `AArch64` 架构上调用时 panic。读操作发生在触发 panic 的屏障调用之前。"]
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
