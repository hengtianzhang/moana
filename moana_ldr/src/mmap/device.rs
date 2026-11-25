//! 加载器的 Device 地址转换。

use moa_uapi::PhysAddr;

pub(crate) static mut BOOT_MMIO_OFFSET: u64 = 0;

/// 将设备物理地址转换到加载器的 Device 映射。
///
/// `phys` 须位于板型配置的 `LOADER_MMIO` 物理范围内。
///
/// # Safety
/// 须在启动主核写入偏移后调用。其他核须先与该写入同步。
///
/// # Panics
/// 转换后的地址超出 `usize` 的取值范围时触发。
#[inline]
pub(crate) unsafe fn phys_to_device_virt(phys: PhysAddr) -> usize {
    // SAFETY: 启动主核在进入 Rust 前写入偏移，调用期间只读。
    let offset = unsafe { BOOT_MMIO_OFFSET };
    let virt = phys.value().wrapping_add(offset);
    usize::try_from(virt).expect("loader Device virtual address exceeds usize")
}
