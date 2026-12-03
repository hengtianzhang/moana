//! 内核虚拟地址布局与映射。

mod descriptor;
mod layout;
mod paging;

pub(crate) use descriptor::Descriptor;
pub(crate) use layout::{
    DEVICE_VIRT_BASE, RAM_VIRT_BASE, device_to_phys, kernel_to_phys, phys_to_device,
    phys_to_kernel, phys_to_virt, virt_to_phys,
};
pub(crate) use paging::{RootPages, init_paging, init_root_vspace};
