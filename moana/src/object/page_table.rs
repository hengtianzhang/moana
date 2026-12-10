// SPDX-License-Identifier: Apache-2.0
//! 非根级页表的能力与挂接、清除操作。

use moa_boot::{PAGE_SIZE, USER_STACK_TOP as USER_TOP};
use moa_types::newtype;
use moa_uapi::{CapRights, ErrorCode, PageTableOp, PhysAddr};

use super::VSpaceCap;
use crate::arch::{self, Descriptor};
use crate::config::KernelConfig;
use crate::kernel::{
    Cap, CapabilityKind, KernelState, Mapping, RawCap, find_table_slot, install_entry, walk,
};
use crate::syscall::{Invocation, InvocationError, Result, invalid_cap};

newtype! {
    /// 页表的 ASID、对齐的虚拟地址以及挂接它的父项覆盖位数。
    pub(crate) struct PageTableMapping(u64);
}

impl PageTableMapping {
    pub(crate) const NONE: Self = Self::from(0);

    pub(crate) const fn new(asid: u16, address: u64, parent_bits: u32) -> Self {
        let address = moa_align::align_down(address, PAGE_SIZE);
        Self::from(Mapping::new(asid, address | parent_bits as u64).value())
    }

    const fn asid(self) -> u16 {
        Mapping::from(self.value()).asid()
    }

    const fn address(self) -> u64 {
        moa_align::align_down(Mapping::from(self.value()).vaddr(), PAGE_SIZE)
    }

    const fn parent_bits(self) -> u32 {
        (Mapping::from(self.value()).vaddr() & (PAGE_SIZE - 1)).truncate()
    }
}

/// 指向一个非根级页表的能力。
pub(crate) type PageTableCap = Cap<{ CapabilityKind::PageTable }>;

impl PageTableCap {
    /// # Safety
    /// 物理地址须指向存活的页表，mapping 须与实际挂接位置一致。
    /// 未映射的页表须已清零。
    pub(crate) const unsafe fn new_page_table(
        physical: PhysAddr,
        mapping: PageTableMapping,
    ) -> Self {
        // SAFETY: 调用方保证页表及其映射记录有效。
        unsafe { Self::new(CapRights::ALL, 0, physical, mapping.value()) }
    }

    pub(crate) const fn mapping(&self) -> PageTableMapping {
        PageTableMapping::from(self.as_raw().data())
    }

    /// # Safety
    /// 映射记录须和页表操作保持一致。
    const unsafe fn with_mapping(&self, mapping: PageTableMapping) -> RawCap {
        // SAFETY: 调用方负责维护页表与映射记录的一致性。
        unsafe { self.as_raw().with_data(mapping.value()) }
    }
}

impl KernelState {
    pub(crate) unsafe fn invoke_page_table<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<()> {
        // SAFETY: 参数长度校验先于读取，提交前验证 ASID、页表路径和最终能力状态。
        unsafe {
            let cap = PageTableCap::unchecked_from(&(*request.slot).cap);
            if request.label == PageTableOp::Unmap.value() {
                let mapping = cap.mapping();
                // 未映射页表已清零，且不能派生副本。
                if mapping == PageTableMapping::NONE {
                    return Ok(());
                }
                if !Self::final_cap(request.slot) {
                    return Err(InvocationError::new(ErrorCode::RevokeFirst));
                }
                let physical = cap.as_raw().physical_address();
                self.detach_page_table::<C>(physical, mapping);
                arch::clear_page(arch::phys_to_virt_ptr::<C, _>(physical));
                (*request.slot).cap = cap.with_mapping(PageTableMapping::NONE);
                return Ok(());
            }
            if request.label != PageTableOp::Map.value() {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            request.require(1, 1)?;
            if cap.mapping() != PageTableMapping::NONE {
                return Err(invalid_cap(0));
            }
            let vspace = VSpaceCap::checked_from(request.cap(0)).ok_or(invalid_cap(1))?;
            let root = self.validate_vspace::<C>(vspace, 1)?;
            let address = request.word(0);
            if address >= USER_TOP {
                return Err(InvocationError::argument(ErrorCode::InvalidArgument, 0));
            }
            let found = walk::<C>(root, address, PAGE_SIZE.ilog2());
            if found.bits == PAGE_SIZE.ilog2() || found.entry.valid() {
                return Err(InvocationError::new(ErrorCode::DeleteFirst));
            }
            let physical = cap.as_raw().physical_address().value();
            install_entry(found.slot, Descriptor::table(physical));
            (*request.slot).cap =
                cap.with_mapping(PageTableMapping::new(vspace.asid(), address, found.bits));
            Ok(())
        }
    }

    /// 摘除父项并失效 TLB。
    ///
    /// # Safety
    /// 调用方持有页表的最后一份能力。mapping 是该能力中记录的非零 ASID 映射。
    pub(crate) unsafe fn detach_page_table<C: KernelConfig>(
        &self,
        physical: PhysAddr,
        mapping: PageTableMapping,
    ) {
        let asid = mapping.asid();
        // SAFETY: 调用方保活表存储，只有匹配物理地址的表描述符才会断开。
        unsafe {
            let root = self.vm.asids.lookup_root(asid);
            if !root.is_null() {
                let address = mapping.address();
                let parent_bits = mapping.parent_bits();
                let slot = find_table_slot::<C>(root, address, parent_bits, physical);
                if !slot.is_null() {
                    slot.write_volatile(0);
                    arch::tlb_invalidate_table::<C>(asid, address, parent_bits);
                }
            }
        }
    }
}
