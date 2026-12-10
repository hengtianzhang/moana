// SPDX-License-Identifier: Apache-2.0
//! 内核 TTBR1 的镜像窗口、RAM 线性映射窗口和设备窗口。
//! 镜像按本核启动时保存的虚实地址偏移换算。

use moa_boot::PAGE_SIZE;
use moa_uapi::PhysAddr;

use crate::arch;
use crate::config::KernelConfig;
use crate::kernel::KERNEL;

/// 板级物理基址在 Device 窗口中的虚拟地址。
pub(crate) const DEVICE_VIRT_BASE: u64 = 0xffff_4000_0000_0000;
/// 板级物理基址在 RAM 窗口中的虚拟地址。
pub(crate) const RAM_VIRT_BASE: u64 = 0xffff_8000_0000_0000;

/// Device 窗口的字节数。
pub(crate) const DEVICE_WINDOW_SIZE: u64 = RAM_VIRT_BASE - DEVICE_VIRT_BASE;
/// RAM 窗口的可用字节数。预留末页，使区间的虚拟结束地址可表示。
pub(crate) const RAM_WINDOW_SIZE: u64 = u64::MAX - RAM_VIRT_BASE + 1 - PAGE_SIZE;

/// 将本核镜像窗口覆盖的物理地址换算为内核虚拟地址，包括镜像前的启动信息。
#[inline]
pub(crate) fn phys_to_kernel(phys: PhysAddr) -> u64 {
    // SAFETY: 本核已初始化偏移并结束对 KERNEL 的独占借用。
    phys.value() + unsafe { KERNEL.get().kimage_voffset }
}

/// 将本核镜像窗口内的虚拟地址还原为物理地址。
#[inline]
pub(crate) fn kernel_to_phys(virt: u64) -> PhysAddr {
    // SAFETY: 本核已初始化偏移并结束对 KERNEL 的独占借用。
    PhysAddr::from(virt - unsafe { KERNEL.get().kimage_voffset })
}

/// 将 RAM 物理地址换算为线性映射虚拟地址。
#[inline]
pub(crate) const fn phys_to_virt<C: KernelConfig>(phys: PhysAddr) -> u64 {
    let offset = const { RAM_VIRT_BASE - C::PHYS_BASE.value() };
    offset + phys.value()
}

/// 将 RAM 物理地址转换为线性映射指针。
#[inline(always)]
pub(crate) const fn phys_to_virt_ptr<C: KernelConfig, T>(phys: PhysAddr) -> *mut T {
    phys_to_virt::<C>(phys) as *mut T
}

/// 将 RAM 线性映射窗口内的虚拟地址还原为物理地址。
#[inline]
pub(crate) const fn virt_to_phys<C: KernelConfig>(virt: u64) -> PhysAddr {
    let offset = const { RAM_VIRT_BASE - C::PHYS_BASE.value() };
    PhysAddr::from(virt - offset)
}

/// 将 MMIO 物理地址换算为设备窗口虚拟地址。
#[inline]
pub(crate) const fn phys_to_device<C: KernelConfig>(phys: PhysAddr) -> usize {
    let offset = const { DEVICE_VIRT_BASE - C::PHYS_BASE.value() };
    arch::word_to_usize(offset + phys.value())
}

const _: () = {
    assert!(RAM_VIRT_BASE + RAM_WINDOW_SIZE == u64::MAX - (PAGE_SIZE - 1));
};
