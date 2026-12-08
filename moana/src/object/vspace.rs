// SPDX-License-Identifier: Apache-2.0
//! 根页表能力、ASID 校验和按虚拟地址维护缓存。

use moa_boot::USER_STACK_TOP as USER_TOP;
use moa_uapi::{CapRights, ErrorCode, FrameOp, PhysAddr, VSpaceOp};

use crate::config::KernelConfig;
use crate::kernel::{Cap, CapabilityKind, KernelState, Mapping, RawCap, invalid_cap, walk};
use crate::syscall::{Invocation, InvocationError};

/// 指向用户地址空间根页表的能力。
pub(crate) type VSpaceCap = Cap<{ CapabilityKind::VSpace }>;

impl VSpaceCap {
    /// # Safety
    /// 物理地址须指向存活的根页表。非零 ASID 须已与此根表登记。
    pub(crate) const unsafe fn new_vspace(physical: PhysAddr, asid: u16) -> Self {
        // SAFETY: 调用方保证根页表和 ASID 登记有效。
        unsafe { Self::new(CapRights::ALL, 0, physical, Mapping::new(asid, 0).value()) }
    }

    pub(crate) const fn mapping(&self) -> Mapping {
        Mapping::from(self.as_raw().data())
    }

    /// # Safety
    /// ASID 须已与此根表登记。
    pub(super) const unsafe fn with_asid(&self, asid: u16) -> RawCap {
        // SAFETY: 调用方保证根页表与 ASID 登记一致。
        unsafe { self.as_raw().with_data(Mapping::new(asid, 0).value()) }
    }
}

const fn user_range(start: u64, end: u64) -> bool {
    start < end && end <= USER_TOP
}

impl KernelState {
    #[inline(always)]
    pub(crate) fn valid_vspace(&self, cap: &RawCap) -> bool {
        let Some(vspace) = VSpaceCap::checked_from(cap) else { return false };
        let mapping = vspace.mapping();
        mapping.vaddr() == 0
            && mapping.asid() != 0
            && self.vm.asids.root(mapping.asid()) == cap.pointer::<u64>()
    }

    #[inline(always)]
    pub(super) fn validate_vspace(
        &self,
        cap: &VSpaceCap,
        index: u64,
    ) -> Result<*mut u64, InvocationError> {
        if cap.mapping().asid() == 0 {
            return Err(invalid_cap(index));
        }
        let root = self.root_for_asid(cap.mapping().asid())?;
        if root != cap.as_raw().pointer::<u64>() {
            return Err(invalid_cap(index));
        }
        Ok(root)
    }

    pub(crate) unsafe fn invoke_vspace<C: KernelConfig>(
        &mut self,
        request: &Invocation,
        cap: &VSpaceCap,
    ) -> Result<(), InvocationError> {
        let operation = match VSpaceOp::try_from(request.label) {
            Some(VSpaceOp::CleanData) => FrameOp::CleanData,
            Some(VSpaceOp::InvalidateData) => FrameOp::InvalidateData,
            Some(VSpaceOp::CleanInvalidateData) => FrameOp::CleanInvalidateData,
            Some(VSpaceOp::UnifyInstruction) => FrameOp::UnifyInstruction,
            None => return Err(InvocationError::new(ErrorCode::IllegalOperation)),
        };
        request.require(2, 0)?;
        // SAFETY: 两个范围字已经验证；根页表须先通过 ASID 身份校验。
        unsafe {
            let start = request.word(0);
            let end = request.word(1);
            if start >= end {
                return Err(InvocationError::argument(ErrorCode::InvalidArgument, 0));
            }
            if !user_range(start, end) {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            let root = self.validate_vspace(cap, 0)?;
            let found = walk(root, start, 12);
            if !found.leaf() {
                return Ok(());
            }
            let size = 1u64 << found.bits;
            let base = moa_align::align_down(start, size);
            if end > base + size {
                return Err(InvocationError::range(base, base + size - 1));
            }
            self.maintain_cache::<C>(operation, &found, root, cap.mapping().asid(), start, end)
        }
    }

    pub(crate) unsafe fn finalise_vspace(&mut self, cap: &VSpaceCap, final_cap: bool) {
        // 删除内部 VSpace 槽后，返回用户态时须重新选择 TTBR0。
        self.syscall.restore_registers = true;
        if final_cap {
            // SAFETY: 最后一份能力仍保活根页表，只删除与此根表一致的登记。
            unsafe { self.vm.asids.delete_root(cap.mapping().asid(), cap.as_raw().pointer()) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::user_range;

    #[test]
    fn user_range_accepts_the_exclusive_address_limit() {
        assert!(user_range(0x50000000, 0x50001000));
        assert!(user_range(0x3ffff000, 0x40001000));
        assert!(user_range((1 << 48) - 4096, 1 << 48));
        assert!(!user_range((1 << 48) - 4096, (1 << 48) + 4096));
        assert!(user_range(0x09000000, 0x09001000));
    }
}
