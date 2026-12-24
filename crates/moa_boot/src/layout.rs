// SPDX-License-Identifier: Apache-2.0
//! Shared startup address and stack size used by the loader, kernel, and linker.

use moa_sizes::Sizes;

/// 48-bit address translation, the number of bytes covered by `TTBR0` and `TTBR1` respectively.
const VA_WINDOW_SIZE: u64 = 1 << 48;

/// Each core's fixed virtual entry point for `TTBR1` is mapped to `0xffff_0000_0000_0000`.
pub const KERNEL_WINDOW_BASE: u64 = VA_WINDOW_SIZE.wrapping_neg();
/// Offset of the kernel load position relative to the entry mapping start.
pub const KERNEL_OFFSET: u64 = u64::SZ_32M;
/// Virtual link base shared by all kernels.
pub const KERNEL_LINK_BASE: u64 = KERNEL_WINDOW_BASE + KERNEL_OFFSET;
/// Location of the entry offset field in the kernel image header. Field is a little-endian u64,
/// relative to the image start.
pub const KERNEL_RESUME_FIELD: usize = 8;

/// The linked virtual base address for user programs.
pub const USER_LINK_BASE: u64 = u64::SZ_4M;
/// The user's initial stack pointer is at `0x0001_0000_0000_0000`, which is the exclusive upper
/// bound of the 48-bit `TTBR0` low-address space.
pub const USER_STACK_TOP: u64 = VA_WINDOW_SIZE;

/// The size of the per-core startup stack for the loader, in bytes.
pub const LOADER_STACK_SIZE: usize = usize::SZ_16K;
/// Boot stack size in bytes per kernel instance.
pub const KERNEL_STACK_SIZE: usize = usize::SZ_16K;
/// Total size of the initial stack region for the first user task, including the startup
/// information at the high address end.
pub const ROOT_TASK_STACK_SIZE: usize = usize::SZ_16K;
