//! 内核使用的架构接口。

mod cache;
mod debug;
mod dispatch;
mod entry;
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
mod fp_context;
mod frame;
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
mod gic;
mod handlers;
mod mmu;
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
mod power;
mod regs;
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
mod resume;
mod timer;
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
mod tlb;
mod trap;

pub(crate) use cache::{
    clean_data, clean_invalidate_data, invalidate_data, sync_debug_instruction, unify_instruction,
};
pub(crate) use debug::reset_debug;
pub(crate) use dispatch::{begin, preemption_pending};
pub use entry::__entry;
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
pub(crate) use fp_context::FpOwner;
pub(crate) use frame::TrapFrame;
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
pub(crate) use gic::{Gic, SpiBank};
pub(crate) use mmu::{clear_page, install_root_ttbr0, install_ttbr1, ttbr0_value};
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
pub(crate) use mmu::{pte_sync, switch_ttbr0};
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
pub(crate) use power::sleep;
pub(crate) use regs::{
    Ctr, DebugSlots, Isar0, Pfr0, asid_bits, cntvct_el0 as counter, read_debug_slots, word_to_usize,
};
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
pub use resume::__resume;
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
pub(crate) use resume::Resume;
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
pub(crate) use tlb::{tlb_invalidate_asid, tlb_invalidate_asid_va};
pub(crate) use trap::disable_exceptions;
