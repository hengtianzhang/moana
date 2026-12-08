// SPDX-License-Identifier: Apache-2.0
//! 静态设备寄存器区间。

use core::alloc::Layout;
use core::intrinsics::{const_allocate, const_make_global};
use core::ptr::NonNull;
use core::{ptr, slice};

use moa_uapi::PhysRange;

/// 从板级配置取得启动和运行期须映射的设备物理区间。
pub const trait MmioRanges<Config: ?Sized> {
    /// 在编译期求值，返回此设备的全部物理寄存器区间。
    fn mmio_ranges(config: &Config) -> &[PhysRange];
}

/// 在编译期按传入顺序将各组 MMIO 区间复制到同一张只读表。
///
/// # Panics
/// 区间表超过地址空间，或运行时调用且表非空时触发。
pub const fn const_mmio_table(mut groups: &[&[PhysRange]]) -> &'static [PhysRange] {
    let mut len = 0usize;
    let mut remaining = groups;
    while let Some((group, rest)) = remaining.split_first() {
        len = len.strict_add(group.len());
        remaining = rest;
    }
    if len == 0 {
        return &[];
    }
    let Ok(layout) = Layout::array::<PhysRange>(len) else {
        panic!("MMIO table exceeds address space");
    };
    // SAFETY: Layout 给出非零大小和有效对齐。运行时调用该 intrinsic 会得到空指针。
    let allocation = unsafe { const_allocate(layout.size(), layout.align()) };
    let allocation =
        NonNull::new(allocation).expect("MMIO table must be built during constant evaluation");
    let ranges = allocation.cast::<PhysRange>().as_ptr();
    // SAFETY: 新分配区恰能容纳所有区间，与各源切片均不重叠。
    // 所有项写入后才将分配区转为不可变的静态数据。
    unsafe {
        let mut dest = ranges;
        while let Some((group, rest)) = groups.split_first() {
            ptr::copy_nonoverlapping(group.as_ptr(), dest, group.len());
            dest = dest.add(group.len());
            groups = rest;
        }
        const_make_global(allocation.as_ptr());
        slice::from_raw_parts(ranges, len)
    }
}
