//! 页表格式、地址转换、内存窗口和 TLB 维护。

mod control;
mod descriptor;
mod layout;
mod tlb;

pub(super) use control::KEEP_VSPACE;
pub(crate) use control::{
    clear_page, install_kernel_mmu, install_root_mmu, mmu_value, pte_sync, switch_mmu,
};
pub(crate) use descriptor::Descriptor;
pub(crate) use layout::{
    DEVICE_VIRT_BASE, DEVICE_WINDOW_SIZE, RAM_VIRT_BASE, RAM_WINDOW_SIZE, kernel_to_phys,
    phys_to_device, phys_to_kernel, phys_to_virt, phys_to_virt_ptr, virt_to_phys,
};
pub(crate) use tlb::{
    tlb_invalidate_asid, tlb_invalidate_asids, tlb_invalidate_leaf, tlb_invalidate_table,
};
