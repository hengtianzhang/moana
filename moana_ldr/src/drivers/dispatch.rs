// SPDX-License-Identifier: Apache-2.0
//! 汇集加载器驱动使用的物理寄存器区间。

use core::alloc::Layout;
use core::intrinsics::{const_allocate, const_make_global};
use core::ptr::NonNull;
use core::{ptr, slice};

use moa_uapi::PhysRange;

use super::{irqchip, serial};
use crate::config::LoaderConfig;

/// 从板级配置取得加载器须映射的设备物理区间。
pub(super) const trait MmioRanges<Config: ?Sized> {
    /// 在编译期求值，返回此设备的全部物理寄存器区间。
    fn mmio_ranges(config: &Config) -> &[PhysRange];
}

/// 在编译期按传入顺序将各组 MMIO 区间复制到同一张只读表。
pub(super) const fn const_mmio_table(mut groups: &[&[PhysRange]]) -> &'static [PhysRange] {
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

/// 返回板型所选串口和中断控制器的全部物理寄存器区间。
pub(crate) const fn devices_ranges<C: LoaderConfig>() -> &'static [PhysRange] {
    const { const_mmio_table(&[serial::mmio_ranges::<C>(), irqchip::mmio_ranges::<C>()]) }
}

#[cfg(test)]
mod tests {
    use moa_uapi::PhysRange;

    use super::const_mmio_table;

    #[test]
    fn preserves_range_order_across_groups() {
        let ranges = const {
            const_mmio_table(&[
                &[PhysRange::new(8, 10)],
                &[],
                &[PhysRange::new(1, 3), PhysRange::new(20, 24)],
                &[PhysRange::new(5, 6)],
            ])
        };
        assert!(ranges.iter().map(|r| (r.start.value(), r.end.value())).eq([
            (8, 10),
            (1, 3),
            (20, 24),
            (5, 6),
        ]));
        assert!(const { const_mmio_table(&[]) }.is_empty());
    }
}
