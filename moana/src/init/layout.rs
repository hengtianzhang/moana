// SPDX-License-Identifier: Apache-2.0
//! 本核的内核镜像和启动临时内存布局。

use core::ptr;

use moa_align::{align_down, align_up};
use moa_boot::{BootInfo, KERNEL_LINK_BASE, PAGE_SIZE};
use moa_uapi::{PhysAddr, PhysRange};

// 内核链接脚本提供这些镜像边界。
unsafe extern "C" {
    static __init_end: u8;
    static __kernel_end: u8;
    static __text_start: u8;
    static __text_end: u8;
}

/// 本核镜像窗口的虚拟地址与物理地址之差。
#[inline(always)]
pub(super) const fn kernel_offset(info: &BootInfo) -> u64 {
    KERNEL_LINK_BASE - info.kernel_phys_base.value()
}

/// 启动信息头、尾随表和加载器交接页表的物理区间。
#[moa_sec_macros::init]
pub(super) fn bootinfo_range(bootinfo: &BootInfo) -> PhysRange {
    let start = PhysAddr::from(ptr::from_ref(bootinfo).addr() as u64 - kernel_offset(bootinfo));
    PhysRange::from(start, u64::from(bootinfo.byte_len))
}

/// 内核镜像的物理区间。
#[moa_sec_macros::init]
pub(super) fn kernel_image(info: &BootInfo) -> PhysRange {
    PhysRange {
        start: info.kernel_phys_base,
        end: PhysAddr::from((&raw const __kernel_end).addr() as u64 - kernel_offset(info)),
    }
}

/// 内核初始化段的物理区间。
#[moa_sec_macros::init]
pub(super) fn kernel_init(info: &BootInfo) -> PhysRange {
    PhysRange {
        start: info.kernel_phys_base,
        end: PhysAddr::from((&raw const __init_end).addr() as u64 - kernel_offset(info)),
    }
}

/// 内核常驻代码的物理区间。
#[moa_sec_macros::init]
pub(super) fn kernel_text(info: &BootInfo) -> PhysRange {
    let offset = kernel_offset(info);
    PhysRange::new(
        (&raw const __text_start).addr() as u64 - offset,
        (&raw const __text_end).addr() as u64 - offset,
    )
}

/// 将包区间扩至整页。结束地址须能向上对齐。
#[moa_sec_macros::init]
pub(super) const fn app_package_pages(package: &PhysRange) -> PhysRange {
    if package.is_empty() {
        return *package;
    }
    PhysRange::new(
        align_down(package.start.value(), PAGE_SIZE),
        align_up(package.end.value(), PAGE_SIZE),
    )
}
