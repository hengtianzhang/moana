//! MMIO register access primitives.
//!
//! The suffixes `b`, `w`, `l` and `q` denote 8-, 16-, 32- and 64-bit registers, respectively.
//!
//! Relaxed operations such as [`readl_relaxed`] issue only volatile accesses. Memory attributes
//! determine device access ordering. Ordered operations such as [`readl`] and [`writel`] insert
//! barriers after reads or before writes and require bare-metal `AArch64`. Handle command
//! completion, DMA cache maintenance and mutual exclusion separately
//! according to the device protocol.
//!
//! Accesses use the target's native byte order. The caller must establish a valid MMIO mapping and
//! use access widths supported by the device.
//! A single 64-bit volatile access may result in multiple device transactions.

#![no_std]

use moa_barrier::{after_mmio_read, before_mmio_write};

/// Generate four accessors per width. `{read,write}_relaxed` use plain volatile accesses and
/// `{read,write}` add I/O barriers.
macro_rules! mmio_accessors {
    (
        $ty:ty, $bits:literal, $read_relaxed:ident, $write_relaxed:ident, $read:ident, $write:ident
    ) => {
        #[doc = concat!($bits, "-bit relaxed MMIO write without barriers.")]
        /// Only the memory type and physical memory attributes provide ordering.
        /// Use a barrier for ordering with normal memory or on weakly ordered I/O.
        ///
        /// # Safety
        ///
        /// `base` must remain mapped, writable and aligned for this MMIO access width.
        /// The device and platform must support this width. The access must not fault,
        /// and device side effects must preserve Rust memory safety.
        #[inline(always)]
        pub unsafe fn $write_relaxed(base: usize, val: $ty) {
            let reg = base as *mut $ty;
            // SAFETY: The caller guarantees a valid MMIO mapping at base, aligned for this width.
            unsafe {
                reg.write_volatile(val);
            }
        }

        #[doc = concat!($bits, "-bit relaxed MMIO read. Ordering matches the relaxed write.")]
        /// # Safety
        ///
        /// `base` must remain mapped, readable and aligned for this MMIO access width.
        /// The device and platform must support this width. The access must not fault,
        /// and device side effects must preserve Rust memory safety.
        #[inline(always)]
        pub unsafe fn $read_relaxed(base: usize) -> $ty {
            let reg = base as *const $ty;
            // SAFETY: The caller guarantees a valid MMIO mapping at base, aligned for this width.
            unsafe { reg.read_volatile() }
        }

        #[doc = concat!($bits, "-bit MMIO write with a [`before_mmio_write`] barrier.")]
        /// Orders earlier writes before this register write in the Outer Shareable domain.
        /// It does not wait for device commands or flush caches for non-coherent DMA.
        ///
        /// # Panics
        ///
        /// Panics unless the target is bare-metal `AArch64`.
        ///
        /// # Safety
        ///
        /// `base` must remain mapped, writable and aligned for this MMIO access width.
        /// The device and platform must support this width. The access must not fault,
        /// and device side effects must preserve Rust memory safety.
        #[inline(always)]
        pub unsafe fn $write(base: usize, val: $ty) {
            before_mmio_write();
            // SAFETY: The caller guarantees that the address is valid and aligned.
            unsafe { $write_relaxed(base, val) };
        }

        #[doc = concat!($bits, "-bit MMIO read. Passes the value to [`after_mmio_read`].")]
        /// Orders this read before later reads and writes in the Outer Shareable domain.
        /// For a delay after a read, also synchronize context before reading the timer.
        ///
        /// # Panics
        ///
        /// Panics after reading the register unless the target is bare-metal `AArch64`.
        ///
        /// # Safety
        ///
        /// `base` must remain mapped, readable and aligned for this MMIO access width.
        /// The device and platform must support this width. The access must not fault,
        /// and device side effects must preserve Rust memory safety.
        #[inline(always)]
        pub unsafe fn $read(base: usize) -> $ty {
            // SAFETY: The caller guarantees that the address is valid and aligned.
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
