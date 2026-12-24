//! Architecture interface used by the kernel.

mod boot;
mod cpu;
mod errata;
mod irq;
mod mmu;
mod power;
mod regs;
mod timer;
mod trap;

pub use boot::__entry;
pub use cpu::__halt;
pub(crate) use cpu::{
    Ctr, DebugControl, DebugRegisterState, FpRegisterState, INSTRUCTION_BYTES, Isar0, Isar1,
    PMU_CYCLE_COUNTER, Pfr0, PmuRegisterState, asid_bits, cache_batch_end, cache_uses_va,
    check_pan, check_pmu, check_user_cache_maintenance, clean_data, clean_invalidate_data,
    invalidate_data, read_debug_slots, unify_instruction, watchpoint_base, word_to_usize,
};
pub(crate) use errata::{
    ErrataState, check_ssbd, mask_index_for_speculation, mask_pointer_for_speculation,
    speculation_barrier,
};
pub(crate) use irq::{
    ItsState, SgiTarget, irqchip_encode_ipi, irqchip_end, irqchip_init_ipi,
    irqchip_init_spi_snapshot, irqchip_mask, irqchip_mmio_ranges, irqchip_send_ipi,
    irqchip_spi_snapshot_layout, irqchip_unmask,
};
pub(crate) use mmu::{
    DEVICE_VIRT_BASE, DEVICE_WINDOW_SIZE, Descriptor, RAM_VIRT_BASE, RAM_WINDOW_SIZE, clear_page,
    install_kernel_mmu, install_root_mmu, mmu_value, phys_to_device, phys_to_virt,
    phys_to_virt_ptr, pte_sync, switch_mmu, tlb_invalidate_asid, tlb_invalidate_asids,
    tlb_invalidate_leaf, tlb_invalidate_table, virt_to_phys,
};
pub use power::__resume;
pub(crate) use power::{PowerState, SleepMode, sleep};
pub(crate) use timer::{Timer, check_user_counter, counter};
pub(crate) use trap::{TrapFrame, begin, preemption_pending};
