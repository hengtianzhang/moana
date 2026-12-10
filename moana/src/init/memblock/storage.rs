// SPDX-License-Identifier: Apache-2.0
//! 用启动分配器准备常驻的对象和数据表。

use core::{ptr, slice};

use super::{Memblock, Result};
use crate::arch;
use crate::config::KernelConfig;

/// 为启动对象分配清零且满足其类型对齐的 RAM 存储。
///
/// # Safety
/// RAM 窗口须已安装，分配区须在对象存活期间保持独占。
#[moa_sec_macros::init]
pub(crate) unsafe fn allocate<C: KernelConfig, T>(
    memblock: &mut Memblock,
    bytes: u64,
    align: u64,
) -> Result<*mut T> {
    let pa = memblock.alloc(bytes, align.max(align_of::<T>() as u64))?;
    let address = arch::phys_to_virt::<C>(pa);
    // SAFETY: 调用方已安装 RAM 窗口，本核独占 memblock 分配的字节。
    unsafe {
        ptr::write_bytes(address as *mut u8, 0, arch::word_to_usize(bytes));
    }
    Ok(address as *mut T)
}

/// 将启动表复制到本核的常驻 RAM。
///
/// # Safety
/// RAM 窗口须已安装，表项须占用存储。分配区须保留至本内核停止使用。
#[moa_sec_macros::init]
pub(crate) unsafe fn copy_boot_table<C: KernelConfig, T: Copy + 'static>(
    memblock: &mut Memblock,
    table: &[T],
) -> Result<&'static [T]> {
    if table.is_empty() {
        return Ok(&[]);
    }
    let storage = memblock.alloc(size_of_val(table) as u64, align_of::<T>() as u64)?;
    let dest = arch::phys_to_virt_ptr::<C, T>(storage);
    // SAFETY: memblock 保留与启动表不相交的常驻内存，复制后仅共享读取。
    unsafe {
        dest.copy_from_nonoverlapping(table.as_ptr(), table.len());
        Ok(slice::from_raw_parts(dest, table.len()))
    }
}
