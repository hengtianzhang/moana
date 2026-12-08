// SPDX-License-Identifier: Apache-2.0
//! 物理页能力、映射和缓存维护。

use moa_boot::USER_STACK_TOP as USER_TOP;
use moa_uapi::{CapRights, ErrorCode, FrameOp, PhysAddr, VmAttributes};

use super::VSpaceCap;
use crate::arch::Descriptor;
use crate::config::KernelConfig;
use crate::kernel::{
    Cap, CapabilityKind, KernelState, Mapping, RawCap, failed_lookup, install_entry, invalid_cap,
    walk,
};
use crate::syscall::{Invocation, InvocationError};

/// 指向一个物理页或块的能力。
pub(crate) type FrameCap = Cap<{ CapabilityKind::Frame }>;

impl FrameCap {
    const SIZE_MASK: u8 = 0x3f;
    const DEVICE_BIT: u8 = 1 << 6;

    /// 创建物理页能力。
    ///
    /// # Safety
    /// 页范围、大小、设备标志和已有映射须由启动或 `Retype` 校验。
    pub(crate) const unsafe fn new_frame(
        physical: PhysAddr,
        mapping: Mapping,
        rights: CapRights,
        size_bits: u8,
        device: bool,
    ) -> Self {
        let private = (size_bits & Self::SIZE_MASK) | if device { Self::DEVICE_BIT } else { 0 };
        // SAFETY: 调用者保证物理页和映射有效，构造器统一写入类型和权限。
        unsafe { Self::new(rights, private, physical, mapping.value()) }
    }

    pub(crate) const fn physical(&self) -> u64 {
        self.as_raw().physical_address().value()
    }

    pub(crate) const fn size_bits(&self) -> u64 {
        (self.meta_private() & Self::SIZE_MASK) as u64
    }

    pub(crate) const fn is_device(&self) -> bool {
        self.meta_private() & Self::DEVICE_BIT != 0
    }

    pub(super) const fn mapping(&self) -> Mapping {
        Mapping::from(self.as_raw().data())
    }

    /// 生成更新过映射记录的槽内编码。
    ///
    /// # Safety
    /// 映射记录须和页表操作保持一致。
    pub(crate) const unsafe fn with_mapping(&self, mapping: Mapping) -> RawCap {
        // SAFETY: 调用者保证映射记录和页表一致。
        unsafe { self.as_raw().with_data(mapping.value()) }
    }
}

impl KernelState {
    pub(crate) unsafe fn invoke_frame<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<(), InvocationError> {
        let operation = FrameOp::try_from(request.label)
            .ok_or(InvocationError::new(ErrorCode::IllegalOperation))?;
        // SAFETY: 分发已确认目标为 Frame，各分支独立校验参数。
        unsafe {
            let cap = FrameCap::unchecked_from(&(*request.slot).cap);
            match operation {
                FrameOp::Map => self.map_frame(request),
                FrameOp::Unmap => {
                    self.unmap_frame(cap);
                    (*request.slot).cap = cap.with_mapping(Mapping::NONE);
                    Ok(())
                },
                FrameOp::GetAddress => {
                    self.syscall.result[0] = cap.physical();
                    self.syscall.result_len = 1;
                    Ok(())
                },
                _ => {
                    request.require(2, 0)?;
                    let start = request.word(0);
                    let end = request.word(1);
                    if start >= end || end > 1 << cap.size_bits() {
                        return Err(InvocationError::argument(ErrorCode::InvalidArgument, 0));
                    }
                    if cap.mapping().asid() == 0 {
                        return Err(InvocationError::new(ErrorCode::IllegalOperation));
                    }
                    let root = self.root_for_asid(cap.mapping().asid())?;
                    let address = cap.mapping().vaddr();
                    let found = walk(root, address, 12);
                    if !found.leaf()
                        || u64::from(found.bits) != cap.size_bits()
                        || found.entry.output() != cap.physical()
                    {
                        return Err(invalid_cap(0));
                    }
                    self.maintain_cache::<C>(
                        operation,
                        &found,
                        root,
                        cap.mapping().asid(),
                        address + start,
                        address + end,
                    )
                },
            }
        }
    }

    #[inline]
    unsafe fn map_frame(&mut self, request: &Invocation) -> Result<(), InvocationError> {
        request.require(3, 1)?;
        // SAFETY: 长度已验证；页表根必须与 ASID 登记匹配才会执行遍历和修改。
        unsafe {
            let cap = FrameCap::unchecked_from(&(*request.slot).cap);
            let vspace = VSpaceCap::checked_from(request.cap(0)).ok_or(invalid_cap(1))?;
            let root = self.validate_vspace(vspace, 1)?;
            let address = request.word(0);
            let bits = cap.size_bits().truncate::<u32>();
            let size = 1u64 << bits;
            if !moa_align::is_aligned(address, size) {
                return Err(InvocationError::new(ErrorCode::AlignmentError));
            }
            // 页或块的大小整除用户窗口，起点已经按该大小对齐。
            if address >= USER_TOP {
                return Err(InvocationError::argument(ErrorCode::InvalidArgument, 0));
            }
            if cap.mapping().asid() != 0 {
                if cap.mapping().asid() != vspace.mapping().asid() {
                    return Err(invalid_cap(1));
                }
                if cap.mapping().vaddr() != address {
                    return Err(InvocationError::argument(ErrorCode::InvalidArgument, 0));
                }
            }
            let rights = CapRights::from(request.word(1) & cap.rights().value());
            let mut attributes = VmAttributes::from(request.word(2));
            if cap.is_device() {
                attributes.insert(VmAttributes::DEVICE);
            }
            let descriptor = Descriptor::user(cap.physical(), bits, rights, attributes)
                .ok_or(InvocationError::argument(ErrorCode::InvalidArgument, 2))?;
            let found = walk(root, address, bits);
            if found.bits != bits || found.entry.is_table(found.bits) {
                return Err(failed_lookup(found.bits));
            }
            if found.entry.valid() {
                found.clear(vspace.mapping().asid(), address);
            }
            install_entry(found.slot, descriptor);
            (*request.slot).cap = cap.with_mapping(Mapping::new(vspace.mapping().asid(), address));
            Ok(())
        }
    }

    #[inline]
    pub(crate) unsafe fn unmap_frame(&mut self, cap: &FrameCap) {
        let Ok(root) = self.root_for_asid(cap.mapping().asid()) else {
            return;
        };
        // SAFETY: ASID 根有效；仅移除大小、物理地址同时匹配的叶描述符。
        unsafe {
            let found = walk(root, cap.mapping().vaddr(), 12);
            if found.leaf()
                && u64::from(found.bits) == cap.size_bits()
                && found.entry.output() == cap.physical()
            {
                found.clear(cap.mapping().asid(), cap.mapping().vaddr());
            }
        }
    }
}
