// SPDX-License-Identifier: Apache-2.0
//! 物理页能力、映射和缓存维护。

use moa_boot::{PAGE_SIZE, PMD_SIZE, PUD_SIZE, USER_STACK_TOP as USER_TOP};
use moa_uapi::{CapRights, ErrorCode, FrameOp, PhysAddr, VmAttributes};

use super::{Tcb, VSpaceCap};
use crate::arch::{self, Descriptor};
use crate::config::KernelConfig;
use crate::kernel::{
    CacheTarget, Cap, CapabilityKind, KernelState, Mapping, RawCap, Walk, clear_leaf,
    install_entry, walk, walk_to_level,
};
use crate::syscall::{Invocation, InvocationError, Result, failed_lookup, invalid_cap};

const PAGE_BITS: u32 = PAGE_SIZE.ilog2();
const PMD_BITS: u32 = PMD_SIZE.ilog2();
const PUD_BITS: u32 = PUD_SIZE.ilog2();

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

    #[inline(always)]
    unsafe fn find_mapping<C: KernelConfig>(
        &self,
        root: *mut u64,
        address: u64,
        bits: u32,
    ) -> Option<Walk> {
        // SAFETY: 根表已登记。目标层的叶类型和物理地址必须同时匹配。
        unsafe {
            match bits {
                PAGE_BITS => self.find_leaf::<C, PAGE_BITS>(root, address),
                PMD_BITS => self.find_leaf::<C, PMD_BITS>(root, address),
                _ => self.find_leaf::<C, PUD_BITS>(root, address),
            }
        }
    }

    #[inline(always)]
    unsafe fn find_leaf<C: KernelConfig, const BITS: u32>(
        &self,
        root: *mut u64,
        address: u64,
    ) -> Option<Walk> {
        // SAFETY: 根表已登记并由调用方保活。
        let found = unsafe { walk_to_level::<C>(root, address, BITS) }?;
        found.entry.matches_leaf(BITS, self.physical()).then_some(found)
    }
}

impl KernelState {
    pub(crate) unsafe fn invoke_frame<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<()> {
        let operation = FrameOp::try_from(request.label)
            .ok_or(InvocationError::new(ErrorCode::IllegalOperation))?;
        // SAFETY: 分发已确认目标为 Frame，各分支独立校验参数。
        unsafe {
            let cap = FrameCap::unchecked_from(&(*request.slot).cap);
            match operation {
                FrameOp::Map => self.map_frame::<C>(request, cap),
                FrameOp::Unmap => {
                    if self.unmap_frame::<C>(cap) {
                        (*request.slot).cap = cap.with_mapping(Mapping::NONE);
                    }
                    Ok(())
                },
                FrameOp::GetAddress => {
                    self.syscall.set_word_reply(cap.physical());
                    Ok(())
                },
                _ => {
                    request.require(2, 0)?;
                    self.maintain_frame_cache::<C, false>(
                        request.thread,
                        cap,
                        operation,
                        request.word(0),
                        request.word(1),
                    )
                },
            }
        }
    }

    #[inline]
    unsafe fn map_frame<C: KernelConfig>(
        &mut self,
        request: &Invocation,
        cap: &FrameCap,
    ) -> Result<()> {
        request.require(3, 1)?;
        // SAFETY: 长度已验证；页表根必须与 ASID 登记匹配才会执行遍历和修改。
        unsafe {
            let vspace = VSpaceCap::checked_from(request.cap(0)).ok_or(invalid_cap(1))?;
            let root = self.validate_vspace::<C>(vspace, 1)?;
            let asid = vspace.asid();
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
            let mapping = cap.mapping();
            if mapping.asid() != 0 {
                if mapping.asid() != asid {
                    return Err(invalid_cap(1));
                }
                if mapping.vaddr() != address {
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
            let found = walk::<C>(root, address, bits);
            if found.bits != bits || found.entry.is_table(found.bits) {
                return Err(failed_lookup(found.bits));
            }
            if found.entry != descriptor {
                if found.entry.valid() {
                    clear_leaf(found.slot, asid, address);
                }
                install_entry(found.slot, descriptor);
            }
            if mapping.asid() == 0 {
                (*request.slot).cap = cap.with_mapping(Mapping::new(asid, address));
            }
            Ok(())
        }
    }

    /// 尝试移除页表项。返回是否有映射记录需要清除。
    #[inline]
    pub(crate) unsafe fn unmap_frame<C: KernelConfig>(&self, cap: &FrameCap) -> bool {
        let mapping = cap.mapping();
        let asid = mapping.asid();
        if asid == 0 {
            return false;
        }
        // SAFETY: ASID 根有效；仅移除大小、物理地址同时匹配的叶描述符。
        unsafe {
            if let Ok(root) = self.root_for_asid(asid)
                && let Some(found) =
                    cap.find_mapping::<C>(root, mapping.vaddr(), cap.size_bits().truncate::<u32>())
            {
                clear_leaf(found.slot, asid, mapping.vaddr());
            }
        }
        true
    }

    /// # Safety
    /// 能力须保持有效，operation 须为 Frame 的缓存维护方法。
    pub(crate) unsafe fn maintain_frame_cache<C: KernelConfig, const SINGLE_LINE: bool>(
        &mut self,
        thread: *mut Tcb,
        cap: &FrameCap,
        operation: FrameOp,
        start: u64,
        end: u64,
    ) -> Result<()> {
        let bits = cap.size_bits().truncate::<u32>();
        if start >= end || end > 1 << bits {
            return Err(InvocationError::argument(ErrorCode::InvalidArgument, 0));
        }
        let mapping = cap.mapping();
        let asid = mapping.asid();
        if asid == 0 {
            return Err(InvocationError::new(ErrorCode::IllegalOperation));
        }
        let root = self.root_for_asid(asid)?;
        let address = mapping.vaddr();
        // SAFETY: ASID 已登记，叶项匹配后整个缓存维护范围都在该映射内。
        unsafe {
            let found = cap.find_mapping::<C>(root, address, bits).ok_or(invalid_cap(0))?;
            self.maintain_cache::<C, SINGLE_LINE>(
                thread,
                operation,
                &CacheTarget {
                    start: address + start,
                    end: address + end,
                    entry: found.entry,
                    bits,
                    kind: CapabilityKind::Frame,
                },
                || arch::mmu_value(arch::virt_to_phys::<C>(root as u64), asid),
            )
        }
    }
}
