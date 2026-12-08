// SPDX-License-Identifier: Apache-2.0
//! 非根级页表的能力与挂接、清除操作。

use moa_boot::USER_STACK_TOP as USER_TOP;
use moa_uapi::{CapRights, ErrorCode, PageTableOp, PhysAddr};

use super::VSpaceCap;
use crate::arch::{self, Descriptor};
use crate::kernel::{
    Cap, CapabilityKind, KernelState, Mapping, RawCap, install_entry, invalid_cap, walk,
};
use crate::syscall::{Invocation, InvocationError};

/// 指向一个非根级页表的能力。
pub(crate) type PageTableCap = Cap<{ CapabilityKind::PageTable }>;

impl PageTableCap {
    /// # Safety
    /// 物理地址须指向存活的页表，映射记录须与其在地址空间中的位置一致。
    pub(crate) const unsafe fn new_page_table(physical: PhysAddr, mapping: Mapping) -> Self {
        // SAFETY: 调用方保证页表及其映射记录有效。
        unsafe { Self::new(CapRights::ALL, 0, physical, mapping.value()) }
    }

    pub(crate) const fn mapping(&self) -> Mapping {
        Mapping::from(self.as_raw().data())
    }

    /// # Safety
    /// 映射记录须和页表操作保持一致。
    const unsafe fn with_mapping(&self, mapping: Mapping) -> RawCap {
        // SAFETY: 调用方负责维护页表与映射记录的一致性。
        unsafe { self.as_raw().with_data(mapping.value()) }
    }
}

impl KernelState {
    pub(crate) unsafe fn invoke_page_table(
        &mut self,
        request: &Invocation,
    ) -> Result<(), InvocationError> {
        let operation = PageTableOp::try_from(request.label)
            .ok_or(InvocationError::new(ErrorCode::IllegalOperation))?;
        // SAFETY: 参数长度校验先于读取，提交前验证 ASID、页表路径和最终能力状态。
        unsafe {
            let cap = PageTableCap::unchecked_from(&(*request.slot).cap);
            if operation == PageTableOp::Unmap {
                if !Self::final_cap(request.slot) {
                    return Err(InvocationError::new(ErrorCode::RevokeFirst));
                }
                self.unmap_page_table(cap);
                (*request.slot).cap = cap.with_mapping(Mapping::NONE);
                return Ok(());
            }
            request.require(2, 1)?;
            if cap.mapping().asid() != 0 {
                return Err(invalid_cap(0));
            }
            let vspace = VSpaceCap::checked_from(request.cap(0)).ok_or(invalid_cap(1))?;
            let root = self.validate_vspace(vspace, 1)?;
            let address = request.word(0);
            if address >= USER_TOP {
                return Err(InvocationError::argument(ErrorCode::InvalidArgument, 0));
            }
            let found = walk(root, address, 12);
            if found.bits == 12 || found.entry.valid() {
                return Err(InvocationError::new(ErrorCode::DeleteFirst));
            }
            let physical = cap.as_raw().physical_address().value();
            install_entry(found.slot, Descriptor::table(physical));
            let base = moa_align::align_down(address, 1u64 << found.bits);
            (*request.slot).cap = cap.with_mapping(Mapping::new(vspace.mapping().asid(), base));
            Ok(())
        }
    }

    pub(crate) unsafe fn unmap_page_table(&mut self, cap: &PageTableCap) {
        // SAFETY: cap 保活表存储；ASID 不存在时旧记录失效，不能修改其他地址空间。
        unsafe {
            if let Ok(root) = self.root_for_asid(cap.mapping().asid()) {
                let address = cap.mapping().vaddr();
                let physical = cap.as_raw().physical_address().value();
                for stop in [39, 30, 21] {
                    let found = walk(root, address, stop);
                    if found.bits == stop
                        && found.entry.is_table(found.bits)
                        && found.entry.output() == physical
                    {
                        found.clear(cap.mapping().asid(), address);
                        break;
                    }
                }
            }
            arch::clear_page(cap.as_raw().pointer());
        }
    }
}
