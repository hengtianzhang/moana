// SPDX-License-Identifier: Apache-2.0
//! Create the root `CNode` and install the fixed capabilities and capabilities
//! for each segment mapping.

use moa_boot::PAGE_SIZE;
use moa_sizes::Sizes;
use moa_uapi::{
    BootMemory, BootSlots, CAP_ADDRESS_BITS, CapData, CapRights, InitialCap, RootBootInfo,
};

use crate::arch;
use crate::config::KernelConfig;
use crate::init::memblock::{Memblock, Result, allocate};
use crate::init::paging::RootPages;
use crate::kernel::{CapabilitySlot, KernelState, Mapping};
use crate::object::{
    AsidControlCap, AsidPool, AsidPoolCap, CNodeCap, DomainControlCap, FpContextCap, FrameCap,
    IrqControlCap, PageTableCap, PageTableMapping, PmuControlCap, PowerControlCap, Refill,
    SchedContext, SchedContextCap, SchedControlCap, Tcb, TcbCap, TcbSlot, VSpaceCap,
};

const FIRST_DYNAMIC_SLOT: u64 = InitialCap::ALL.last().unwrap().value() + 1;

pub(super) const ROOT_ASID: u16 = 1;

pub(super) const ROOT_SC_BYTES: u64 = u64::SZ_256;
pub(super) const ROOT_SC_CAPACITY: u64 =
    (ROOT_SC_BYTES - size_of::<SchedContext>() as u64) / size_of::<Refill>() as u64;

pub(super) struct MappingSlots {
    pub(super) image_frames: BootSlots,
    pub(super) stack_frames: BootSlots,
    pub(super) page_tables: BootSlots,
}

impl MappingSlots {
    #[moa_sec_macros::init]
    pub(super) unsafe fn new<C: KernelConfig>(pages: &RootPages, stack_base: u64) -> Self {
        let mut image_end = FIRST_DYNAMIC_SLOT;
        let mut stack_pages = 0;
        let mut table_pages = 0;
        // SAFETY: The kernel RAM window is installed. The root task page table
        // has not yet been enabled.
        unsafe {
            pages.visit_mappings::<C>(|_, address, bits| {
                if bits > PAGE_SIZE.ilog2() {
                    table_pages += 1;
                } else if address >= stack_base {
                    stack_pages += 1;
                } else if address != pages.ipc_address {
                    image_end += 1;
                }
            });
        }
        let stack_end = image_end + stack_pages;
        Self {
            image_frames: BootSlots { start: FIRST_DYNAMIC_SLOT, end: image_end },
            stack_frames: BootSlots { start: image_end, end: stack_end },
            page_tables: BootSlots { start: stack_end, end: stack_end + table_pages },
        }
    }

    #[moa_sec_macros::init]
    pub(super) unsafe fn install<C: KernelConfig>(
        &self,
        pages: &RootPages,
        stack_base: u64,
        cnode: *mut CapabilitySlot,
    ) {
        let mut image = self.image_frames.start;
        let mut stack = self.stack_frames.start;
        let mut tables = self.page_tables.start;
        // SAFETY: The root task page table remains unchanged, and each target slot is pre-reserved
        // by the same traversal count during this pass.
        unsafe {
            pages.visit_mappings::<C>(|physical, address, bits| {
                let (slot, cap) = if bits > PAGE_SIZE.ilog2() {
                    let mapping = PageTableMapping::new(ROOT_ASID, address, bits);
                    let cap = PageTableCap::new_page_table(physical, mapping).into_raw();
                    (&mut tables, cap)
                } else if address == pages.ipc_address {
                    // IPC buffer pages occupy a fixed capability slot.
                    return;
                } else {
                    let slot = if address >= stack_base { &mut stack } else { &mut image };
                    let mapping = Mapping::new(ROOT_ASID, address);
                    let cap = FrameCap::new_frame(physical, mapping, CapRights::ALL, 12, false);
                    (slot, cap.into_raw())
                };
                cnode.add(arch::word_to_usize(*slot)).write(CapabilitySlot::new(cap));
                *slot += 1;
            });
        }
        assert_eq!(image, self.image_frames.end);
        assert_eq!(stack, self.stack_frames.end);
        assert_eq!(tables, self.page_tables.end);
    }
}

#[moa_sec_macros::init]
pub(super) unsafe fn root_cnode<C: KernelConfig>(
    memblock: &mut Memblock,
    pages: &RootPages,
    mappings: &MappingSlots,
    tcb: *mut Tcb,
    sc: *mut SchedContext,
    pool: *mut AsidPool,
) -> Result<(*mut CapabilitySlot, u8)> {
    // SAFETY: The object is from exclusive boot allocation of this core, and the target slot has
    // just been zeroed.
    unsafe {
        let first_slot = mappings.page_tables.end;
        // Root CNode allocation may also split intervals, reserving slots according to the number
        // of entries the boot information page can hold.
        let grants = (usize::SZ_4K - size_of::<RootBootInfo>()) / size_of::<BootMemory>();
        let slots = (arch::word_to_usize(first_slot) + grants + 256).next_power_of_two();
        let bytes = (slots * size_of::<CapabilitySlot>()) as u64;
        let cnode = allocate::<C, CapabilitySlot>(memblock, bytes, bytes)?;
        let radix = moa_align::floor_log2(slots).truncate();
        let root_cap = CNodeCap::new_cnode(
            arch::virt_to_phys::<C>(cnode as u64),
            CapData::cnode(0, CAP_ADDRESS_BITS - u64::from(radix)),
            CapRights::ALL,
            radix,
        );
        cnode
            .add(arch::word_to_usize(InitialCap::RootCNode.value()))
            .write(CapabilitySlot::new(root_cap.into_raw()));
        for (slot, cap) in [
            (InitialCap::RootTcb, TcbCap::new_tcb(arch::virt_to_phys::<C>(tcb as u64)).into_raw()),
            (InitialCap::RootVSpace, VSpaceCap::new_vspace(pages.pgd, ROOT_ASID).into_raw()),
            (
                InitialCap::AsidPool,
                AsidPoolCap::new_registered(arch::virt_to_phys::<C>(pool as u64), 0).into_raw(),
            ),
            (
                InitialCap::IpcBufferFrame,
                FrameCap::new_frame(
                    pages.ipc_page,
                    Mapping::new(ROOT_ASID, pages.ipc_address),
                    CapRights::ALL,
                    12,
                    false,
                )
                .into_raw(),
            ),
        ] {
            cnode.add(arch::word_to_usize(slot.value())).write(CapabilitySlot::new(cap));
        }
        for (slot, cap) in [
            (
                InitialCap::RootFpContext,
                FpContextCap::new_with_rights_phys(
                    CapRights::ALL,
                    arch::virt_to_phys::<C>((*tcb).fp as u64),
                )
                .into_raw(),
            ),
            (
                InitialCap::RootSchedContext,
                SchedContextCap::new_sched_context(
                    arch::virt_to_phys::<C>(sc as u64),
                    ROOT_SC_CAPACITY,
                )
                .into_raw(),
            ),
            (InitialCap::SchedControl, SchedControlCap::new_with_rights(CapRights::ALL).into_raw()),
            (InitialCap::IrqControl, IrqControlCap::new_with_rights(CapRights::ALL).into_raw()),
            (InitialCap::AsidControl, AsidControlCap::new_with_rights(CapRights::ALL).into_raw()),
            (
                InitialCap::DomainControl,
                DomainControlCap::new_with_rights(CapRights::ALL).into_raw(),
            ),
            (InitialCap::PowerControl, PowerControlCap::new_with_rights(CapRights::ALL).into_raw()),
            (InitialCap::PmuControl, PmuControlCap::new_with_rights(CapRights::WRITE).into_raw()),
        ] {
            cnode.add(arch::word_to_usize(slot.value())).write(CapabilitySlot::new(cap));
        }
        for (slot, dest) in [
            (InitialCap::RootCNode, &raw mut (*tcb).slots[TcbSlot::CSpace.value()]),
            (InitialCap::RootVSpace, &raw mut (*tcb).slots[TcbSlot::VSpace.value()]),
            (InitialCap::IpcBufferFrame, &raw mut (*tcb).slots[TcbSlot::IpcBuffer.value()]),
        ] {
            let source = cnode.add(arch::word_to_usize(slot.value()));
            let cap = KernelState::derive_cap(source, &(*source).cap).unwrap();
            KernelState::insert_cap(source, dest, cap);
        }

        Ok((cnode, radix))
    }
}
