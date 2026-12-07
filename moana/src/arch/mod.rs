//! 内核使用的架构接口。

mod cache;
mod debug;
mod descriptor;
mod entry;
mod fp;
mod frame;
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
mod gic;
mod halt;
mod handler;
mod layout;
mod mmu;
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
mod power;
mod regs;
mod resume;
mod timer;
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
mod tlb;
mod trap;
mod word;

pub(crate) use cache::{clean_data, clean_invalidate_data, invalidate_data, unify_instruction};
pub(crate) use debug::reset_debug;
pub(crate) use descriptor::Descriptor;
pub use entry::__entry;
pub(crate) use fp::FpOwner;
pub(crate) use frame::TrapFrame;
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
pub(crate) use gic::{Gic, SpiBank};
pub use halt::__halt;
pub(crate) use handler::{begin, preemption_pending};
pub(crate) use layout::{
    DEVICE_VIRT_BASE, RAM_VIRT_BASE, device_to_phys, kernel_to_phys, phys_to_device,
    phys_to_kernel, phys_to_virt, phys_to_virt_ptr, virt_to_phys,
};
pub(crate) use mmu::{clear_page, install_root_ttbr0, install_ttbr1, ttbr0_value};
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
pub(crate) use mmu::{pte_sync, switch_ttbr0};
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
pub(crate) use power::sleep;
pub(crate) use regs::{
    Ctr, DebugSlots, Isar0, Pfr0, asid_bits, cntvct_el0 as counter, read_debug_slots,
};
pub use resume::__resume;
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
pub(crate) use resume::Resume;
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
pub(crate) use tlb::{tlb_invalidate_asid, tlb_invalidate_asid_va};
pub(crate) use word::word_to_usize;
