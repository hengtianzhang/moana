//! 从示例保留的首个共享内存区间映射协调页。

use core::sync::atomic::AtomicU64;
use core::{ptr, slice};

use moana_std::boot::BootMemoryKind;
use moana_std::cap::{self, Cap, CapRights, ObjectType, VmAttributes};
use moana_std::moa::sizes::Sizes;

use super::Setup;

/// 从启动配置保留的首个共享区间取得协调页。
///
/// # Panics
/// 共享区缺失或 Frame 无法派生时触发。
///
/// # Safety
/// 首个共享区须由示例独占，物理页在参与核启动前已清零。
/// 各核在统一的共享属性下访问，调用期间根线程独占目标虚拟地址和分配槽。
pub unsafe fn shared_page(setup: &mut Setup, address: usize) -> &'static [AtomicU64] {
    let region = setup
        .memory
        .iter()
        .find(|region| region.kind == BootMemoryKind::Shared)
        .expect("shared coordination region");
    let slot = setup.slots(1);
    // SAFETY: 调用者确保此帧不会被其他用途的 Retype 或映射占用。
    unsafe {
        cap::untyped_retype(Cap::from(region.slot), ObjectType::Page4K, 0, &setup.root, slot, 1, 0)
            .expect("retype shared coordination page");
        setup.map(
            Cap::from(slot),
            Setup::vspace(),
            address as u64,
            CapRights::READ | CapRights::WRITE,
            VmAttributes::UXN,
        );
        let page = ptr::with_exposed_provenance(address);
        slice::from_raw_parts(page, usize::SZ_4K / size_of::<AtomicU64>())
    }
}
