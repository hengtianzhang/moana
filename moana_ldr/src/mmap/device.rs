//! 加载器的 Device 地址转换。

use core::sync::atomic::{AtomicU64, Ordering};

use moa_uapi::PhysAddr;

// 主核入口汇编按 u64 布局写入。在启动从核前完成发布，之后此值只读。
pub(crate) static BOOT_MMIO_OFFSET: AtomicU64 = AtomicU64::new(0);

/// 将设备物理地址转换到加载器的 Device 映射。
///
/// `phys` 须位于串口或中断控制器驱动声明的物理区间内。
///
/// 主核完成页表切换并写入偏移后，返回值才对应 Device 窗口。
///
/// # Panics
/// 转换后的地址超出 `usize` 的取值范围时触发。
#[inline]
pub(crate) fn phys_to_device_virt(phys: PhysAddr) -> usize {
    let offset = BOOT_MMIO_OFFSET.load(Ordering::Relaxed);
    let virt = phys.value().wrapping_add(offset);
    usize::try_from(virt).expect("loader Device virtual address exceeds usize")
}
