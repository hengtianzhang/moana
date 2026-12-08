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
mod power;
mod regs;
mod resume;
mod sgi;
mod timer;
mod tlb;
mod trap;
mod word;

pub(crate) use cache::{clean_data, clean_invalidate_data, invalidate_data, unify_instruction};
pub(crate) use debug::{
    DebugControl, DebugRegisterState, INSTRUCTION_BYTES, reset_debug, watchpoint_base,
};
pub(crate) use descriptor::Descriptor;
pub use entry::__entry;
pub(crate) use fp::FpRegisterState;
pub(crate) use frame::TrapFrame;
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
pub(crate) use gic::{bind_irqchip, mask_irq};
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
pub(crate) use power::SpiBank;
pub(crate) use power::{PowerState, sleep};
pub(crate) use regs::{Ctr, Isar0, Pfr0, asid_bits, counter, read_debug_slots};
pub use resume::__resume;
pub(crate) use sgi::{SGI_TARGET_LIST, send_sgi, send_sgi_groups, sgi_target};
pub(crate) use tlb::{tlb_invalidate_asid, tlb_invalidate_asid_va};
pub(crate) use word::word_to_usize;
