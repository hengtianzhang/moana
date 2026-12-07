// SPDX-License-Identifier: Apache-2.0
//! 内核 TTBR1 的镜像窗口、RAM 线性映射窗口和设备窗口。
//! 镜像按本核启动时保存的虚实地址偏移换算，RAM 和设备窗口各覆盖 64 TiB 物理地址空间。

use moa_sizes::Sizes;
use moa_uapi::PhysAddr;

use crate::arch;
use crate::kernel::KERNEL;

/// Device 映射中物理地址零对应的虚拟地址。
pub(crate) const DEVICE_VIRT_BASE: u64 = 0xffff_4000_0000_0000;
/// RAM 线性映射中物理地址零对应的虚拟地址。
pub(crate) const RAM_VIRT_BASE: u64 = 0xffff_8000_0000_0000;

/// 将本核镜像窗口覆盖的物理地址换算为内核虚拟地址，包括镜像前的启动信息。
#[inline]
pub(crate) fn phys_to_kernel(phys: PhysAddr) -> u64 {
    // SAFETY: 本核已初始化偏移并结束对 KERNEL 的独占借用。
    phys.value() + unsafe { KERNEL.get().vm.kimage_voffset }
}

/// 将本核镜像窗口内的虚拟地址还原为物理地址。
#[inline]
pub(crate) fn kernel_to_phys(virt: u64) -> PhysAddr {
    // SAFETY: 本核已初始化偏移并结束对 KERNEL 的独占借用。
    PhysAddr::from(virt - unsafe { KERNEL.get().vm.kimage_voffset })
}

/// 将 RAM 物理地址换算为线性映射虚拟地址。
#[inline]
pub(crate) const fn phys_to_virt(phys: PhysAddr) -> u64 {
    RAM_VIRT_BASE + phys.value()
}

/// 还原 RAM 对象指针。宿主测试用低 48 位保存对象地址。
#[inline(always)]
pub(crate) const fn phys_to_ptr<T>(phys: PhysAddr) -> *mut T {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            phys_to_virt(phys) as *mut T
        }
        _ => {
            let signed = i64::from_ne_bytes((phys.value() << 16).to_ne_bytes());
            (signed >> 16) as *mut T
        }
    }
}

/// 将 RAM 线性映射窗口内的虚拟地址还原为物理地址。
#[inline]
pub(crate) const fn virt_to_phys(virt: u64) -> PhysAddr {
    PhysAddr::from(virt - RAM_VIRT_BASE)
}

/// 将 MMIO 物理地址换算为设备窗口虚拟地址。
#[inline]
pub(crate) const fn phys_to_device(phys: PhysAddr) -> usize {
    arch::word_to_usize(DEVICE_VIRT_BASE + phys.value())
}

/// 将设备窗口内的虚拟地址还原为 MMIO 物理地址。
#[inline]
pub(crate) const fn device_to_phys(virt: u64) -> PhysAddr {
    PhysAddr::from(virt - DEVICE_VIRT_BASE)
}

const _: () = {
    use crate::arch::{
        DEVICE_VIRT_BASE, RAM_VIRT_BASE, device_to_phys, phys_to_device, phys_to_kernel,
        phys_to_virt, virt_to_phys,
    };

    let _: fn(PhysAddr) -> u64 = phys_to_kernel;
    let last = PhysAddr::from(u64::SZ_64T - 1);
    assert!(device_to_phys(DEVICE_VIRT_BASE).value() == 0);
    assert!(phys_to_device(last) as u64 == RAM_VIRT_BASE - 1);
    assert!(virt_to_phys(RAM_VIRT_BASE).value() == 0);
    assert!(phys_to_virt(last) == RAM_VIRT_BASE + last.value());
};
