// SPDX-License-Identifier: Apache-2.0
//! 四级页表遍历、映射记录及 ASID 生命周期。

use core::ptr;

use moa_boot::USER_STACK_TOP as USER_TOP;
use moa_types::newtype;
use moa_uapi::{
    AsidControlOp, AsidPoolOp, CapRights, ErrorCode, FrameOp, LookupError, PageTableOp, PhysAddr,
    VSpaceOp, VmAttributes,
};

use super::{AsidPoolCap, AsidPoolEntry, FrameCap};
use crate::arch;
use crate::arch::Descriptor;
use crate::config::KernelConfig;
use crate::kernel::{CapabilityKind, CapabilitySlot, KernelState, RawCap};
use crate::syscall::{Invocation, InvocationError};

/// 本核的用户地址空间登记表和空映射。
#[derive(Debug)]
#[repr(C)]
pub(crate) struct VmState {
    pub(crate) asid_pools: [AsidPoolEntry; 128],
    pub(crate) empty_mmu: u64,
}

impl VmState {
    pub(crate) const fn new() -> Self {
        Self { asid_pools: [AsidPoolEntry::EMPTY; 128], empty_mmu: 0 }
    }
}

// VmState 自身按 8 字节对齐，登记表的 16 字节对齐取决于它在 KernelState 中的位置。
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
const _: () = {
    use core::mem::offset_of;

    use moa_sizes::Sizes;

    assert!(moa_align::is_aligned(offset_of!(KernelState, vm.asid_pools), usize::SZ_16));
};

newtype! {
    /// Frame、PageTable 和 VSpace 能力的映射记录。ASID 为零表示未映射。
    pub(crate) struct Mapping(u64);
}

impl Mapping {
    pub(super) const NONE: Self = Self::from(0);

    pub(crate) const fn new(asid: u16, address: u64) -> Self {
        Self::from((address << 16) | asid as u64)
    }

    pub(crate) const fn asid(self) -> u16 {
        (self.value() & 0xffff) as u16
    }

    pub(super) const fn vaddr(self) -> u64 {
        self.value() >> 16
    }
}

impl RawCap {
    pub(crate) const fn mapping(&self) -> Mapping {
        Mapping::from(self.data())
    }

    /// 调用方须使映射记录与能力对应的页表操作一致。
    #[must_use]
    pub(super) const unsafe fn with_mapping(&self, mapping: Mapping) -> Self {
        // SAFETY: 调用方负责维护映射记录。
        unsafe { self.with_data(mapping.value()) }
    }
}

#[derive(Clone, Copy, Debug)]
struct Walk {
    slot: *mut u64,
    bits: u32,
    entry: Descriptor,
}

impl Walk {
    const fn leaf(&self) -> bool {
        self.entry.valid() && !self.entry.is_table(self.bits)
    }

    /// 先断开旧描述符，再完成本核相应范围的 TLB 失效。
    unsafe fn clear(&self, asid: u16, address: u64) {
        // SAFETY: 调用方已确认此项仍属于待撤销映射，本核独占页表写入。
        unsafe {
            ptr::write_volatile(self.slot, 0);
            #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
            {
                if self.leaf() {
                    arch::tlb_invalidate_asid_va(asid, address);
                } else {
                    arch::tlb_invalidate_asid(asid);
                }
            }
        }
        let _ = (asid, address);
    }
}

const fn invalid_cap(index: u64) -> InvocationError {
    InvocationError::argument(ErrorCode::InvalidCapability, index)
}

fn failed_lookup(bits: u32) -> InvocationError {
    let bits_left = bits.truncate();
    InvocationError::Lookup { source: false, reason: LookupError::MissingCapability { bits_left } }
}

const fn user_range(start: u64, end: u64) -> bool {
    start < end && end <= USER_TOP
}

#[inline(always)]
unsafe fn walk(root: *mut u64, address: u64, stop: u32) -> Walk {
    let mut table = root;
    for bits in [39, 30, 21, 12] {
        let index = ((address >> bits) & 511) as usize;
        // SAFETY: 根表由 ASID 登记保证有效，表描述符仅由内核建立且指向完整页表。
        unsafe {
            let slot = table.add(index);
            let entry = Descriptor::from(ptr::read_volatile(slot));
            if bits <= stop || !entry.is_table(bits) {
                return Walk { slot, bits, entry };
            }
            table = arch::phys_to_virt_ptr(PhysAddr::from(entry.output()));
        }
    }
    unreachable!()
}

unsafe fn install_entry(slot: *mut u64, descriptor: Descriptor) {
    // SAFETY: 此项为空，旧翻译的失效已完成；新描述符必须对页表遍历可见。
    unsafe {
        ptr::write_volatile(slot, descriptor.value());
        #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
        {
            arch::pte_sync();
        }
    }
}

impl KernelState {
    pub(crate) unsafe fn invoke_vm<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<(), InvocationError> {
        // SAFETY: dispatch 保证调用槽有效，各方法独立校验其消息布局。
        unsafe {
            let cap = &(*request.slot).cap;
            match cap.kind() {
                Some(CapabilityKind::PageTable) => self.invoke_page_table(request),
                Some(CapabilityKind::VSpace) => self.invoke_vspace::<C>(request, cap),
                Some(CapabilityKind::AsidControl) => self.configure_asid_pool::<C>(request),
                _ => {
                    let pool = AsidPoolCap::try_from_configured(cap)
                        .ok_or_else(|| InvocationError::new(ErrorCode::IllegalOperation))?;
                    self.assign_asid::<C>(request, pool)
                },
            }
        }
    }

    /// 单条缓存行的操作有界，沿用当前预算截止点及完整的页表权限检查。
    pub(crate) unsafe fn fast_cache_line<C: KernelConfig>(
        &mut self,
        thread: *mut super::Tcb,
        slot: *mut CapabilitySlot,
        target: &RawCap,
        info: moa_uapi::MessageInfo,
    ) -> bool {
        use moa_sizes::Sizes;

        let label = info.label();
        let is_frame = target.is_kind(CapabilityKind::Frame);
        let cache = if is_frame {
            matches!(
                FrameOp::try_from(label),
                Some(
                    FrameOp::CleanData
                        | FrameOp::InvalidateData
                        | FrameOp::CleanInvalidateData
                        | FrameOp::UnifyInstruction
                )
            )
        } else if target.is_kind(CapabilityKind::VSpace) {
            matches!(
                VSpaceOp::try_from(label),
                Some(
                    VSpaceOp::CleanData
                        | VSpaceOp::InvalidateData
                        | VSpaceOp::CleanInvalidateData
                        | VSpaceOp::UnifyInstruction
                )
            )
        } else {
            false
        };
        if !cache || info.nr_mrs() != 2 {
            return false;
        }
        // SAFETY: cache 已验证目标类型。消息字来自已保存的现场，
        // 小范围请求仍经过完整的映射校验。
        unsafe {
            let start = (*thread).frame.user.x[2];
            let end = (*thread).frame.user.x[3];
            if start >= end
                || (start ^ (end - 1))
                    >= u64::from(C::DCACHE_MAINTENANCE_STEP_BYTES).min(u64::SZ_4K)
            {
                return false;
            }
            let Ok(request) = Invocation::decode(thread, slot) else { return false };
            if is_frame {
                self.invoke_frame::<C>(&request).is_ok()
            } else {
                self.invoke_vspace::<C>(&request, target).is_ok()
            }
        }
    }

    #[inline(always)]
    pub(crate) fn valid_vspace(&self, cap: &RawCap) -> bool {
        if !cap.is_kind(CapabilityKind::VSpace) {
            return false;
        }
        let mapping = cap.mapping();
        mapping.vaddr() == 0
            && mapping.asid() != 0
            && self.asid_root(mapping.asid()) == cap.pointer::<u64>()
    }

    #[inline]
    fn asid_root(&self, identifier: u16) -> *mut u64 {
        let index = usize::from(identifier);
        let entry = &self.vm.asid_pools[index / 512];
        if index % 512 >= entry.initialized {
            return ptr::null_mut();
        }
        // SAFETY: 池登记期间由本核保活，根槽仅在分配、撤销 ASID 时更新。
        unsafe { (*entry.pool).roots[index % 512] }
    }

    #[inline(always)]
    fn root_for_asid(&self, identifier: u16) -> Result<*mut u64, InvocationError> {
        let root = self.asid_root(identifier);
        if root.is_null() { Err(failed_lookup(0)) } else { Ok(root) }
    }

    #[inline(always)]
    fn validate_vspace(&self, cap: &RawCap, index: u64) -> Result<*mut u64, InvocationError> {
        if !cap.is_kind(CapabilityKind::VSpace) || cap.mapping().asid() == 0 {
            return Err(invalid_cap(index));
        }
        let root = self.root_for_asid(cap.mapping().asid())?;
        if root != cap.pointer::<u64>() {
            return Err(invalid_cap(index));
        }
        Ok(root)
    }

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
            let vspace = request.cap(0);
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
    unsafe fn unmap_frame(&mut self, cap: &FrameCap) {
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

    unsafe fn invoke_page_table(&mut self, request: &Invocation) -> Result<(), InvocationError> {
        let operation = PageTableOp::try_from(request.label)
            .ok_or(InvocationError::new(ErrorCode::IllegalOperation))?;
        // SAFETY: 参数长度校验先于读取，提交前验证 ASID、页表路径和最终能力状态。
        unsafe {
            let cap = &(*request.slot).cap;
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
            let vspace = request.cap(0);
            let root = self.validate_vspace(vspace, 1)?;
            let address = request.word(0);
            if address >= USER_TOP {
                return Err(InvocationError::argument(ErrorCode::InvalidArgument, 0));
            }
            let found = walk(root, address, 12);
            if found.bits == 12 || found.entry.valid() {
                return Err(InvocationError::new(ErrorCode::DeleteFirst));
            }
            let physical = cap.physical_address().value();
            install_entry(found.slot, Descriptor::table(physical));
            let base = moa_align::align_down(address, 1u64 << found.bits);
            (*request.slot).cap = cap.with_mapping(Mapping::new(vspace.mapping().asid(), base));
            Ok(())
        }
    }

    unsafe fn unmap_page_table(&mut self, cap: &RawCap) {
        // SAFETY: cap 保活表存储；ASID 不存在时旧记录失效，不能修改其他地址空间。
        unsafe {
            if let Ok(root) = self.root_for_asid(cap.mapping().asid()) {
                let address = cap.mapping().vaddr();
                let physical = cap.physical_address().value();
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
            arch::clear_page(cap.pointer());
        }
    }

    unsafe fn invoke_vspace<C: KernelConfig>(
        &mut self,
        request: &Invocation,
        cap: &RawCap,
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

    unsafe fn maintain_cache<C: KernelConfig>(
        &self,
        operation: FrameOp,
        found: &Walk,
        root: *mut u64,
        asid: u16,
        start: u64,
        end: u64,
    ) -> Result<(), InvocationError> {
        if found.entry.device()
            || (operation == FrameOp::InvalidateData && !found.entry.user_writable())
        {
            return Err(InvocationError::new(ErrorCode::IllegalOperation));
        }
        // SAFETY: 调用前已安装目标地址空间并验证整段映射。
        let maintain = || unsafe {
            match operation {
                FrameOp::CleanData => arch::clean_data::<C>(start, end),
                FrameOp::InvalidateData => arch::invalidate_data::<C>(start, end),
                FrameOp::CleanInvalidateData => arch::clean_invalidate_data::<C>(start, end),
                FrameOp::UnifyInstruction => arch::unify_instruction::<C>(start, end),
                _ => unreachable!(),
            }
        };
        #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
        {
            let ttbr = arch::ttbr0_value(arch::virt_to_phys(root as u64).value(), asid);
            let needs_va = operation != FrameOp::UnifyInstruction
                || !(C::CPU_CAP.has_cache_idc && C::CPU_CAP.has_cache_dic);
            let switch = needs_va && ttbr != self.context.active_mmu;
            // SAFETY: ASID、根表和整段叶映射已核验。本核在异常屏蔽期间完成维护并恢复 TTBR0。
            unsafe {
                if switch {
                    arch::switch_ttbr0(ttbr);
                }
                maintain();
                if switch {
                    arch::switch_ttbr0(self.context.active_mmu);
                }
            }
            Ok(())
        }
        #[cfg(not(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat")))]
        {
            let _ = (self, root, asid, maintain);
            Err(InvocationError::new(ErrorCode::IllegalOperation))
        }
    }

    unsafe fn configure_asid_pool<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<(), InvocationError> {
        if AsidControlOp::try_from(request.label) != Some(AsidControlOp::ConfigurePool) {
            return Err(InvocationError::new(ErrorCode::IllegalOperation));
        }
        request.require(0, 1)?;
        // SAFETY: Retype 已分配对齐的池。未配置时能力没有副本，可原地启用。
        unsafe {
            let cap: &AsidPoolCap = request.typed_cap(0)?;
            if cap.is_configured() {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            let pool_index = self.vm.asid_pools[..(1usize << C::ASID_BITS).div_ceil(512)]
                .iter()
                .position(|entry| entry.pool.is_null())
                .ok_or(InvocationError::new(ErrorCode::DeleteFirst))?;
            let pool = cap.pool();
            let physical = cap.as_raw().physical_address();
            let base = (pool_index * 512) as u64;
            self.vm.asid_pools[pool_index] = AsidPoolEntry { pool, initialized: 1 };
            (*request.extra[0]).cap = AsidPoolCap::new_pool(physical, base).into_raw();
            Ok(())
        }
    }

    unsafe fn assign_asid<C: KernelConfig>(
        &mut self,
        request: &Invocation,
        cap: &AsidPoolCap,
    ) -> Result<(), InvocationError> {
        if AsidPoolOp::try_from(request.label) != Some(AsidPoolOp::Assign) {
            return Err(InvocationError::new(ErrorCode::IllegalOperation));
        }
        request.require(0, 1)?;
        // SAFETY: 池指针必须匹配全局登记，目标 VSpace 还没有可派生的 ASID。
        unsafe {
            let vspace = request.cap(0);
            if !vspace.is_kind(CapabilityKind::VSpace) || vspace.mapping().asid() != 0 {
                return Err(invalid_cap(1));
            }
            let base = arch::word_to_usize(cap.base());
            if base >= 1usize << C::ASID_BITS || !base.is_multiple_of(512) {
                return Err(invalid_cap(0));
            }
            let entry = &mut self.vm.asid_pools[base / 512];
            if entry.pool.is_null() {
                return Err(failed_lookup(0));
            }
            if entry.pool != cap.pool() {
                return Err(invalid_cap(0));
            }
            let first = usize::from(base == 0);
            let end = ((1usize << C::ASID_BITS) - base).min(512);
            let available = entry
                .assign(first, end, vspace.pointer())
                .ok_or(InvocationError::new(ErrorCode::DeleteFirst))?;
            let number = (base + available).truncate();
            (*request.extra[0]).cap = vspace.with_mapping(Mapping::new(number, 0));
            Ok(())
        }
    }

    unsafe fn delete_asid(&mut self, identifier: u16, root: *mut u64) {
        let index = usize::from(identifier);
        if identifier == 0 || self.asid_root(identifier) != root {
            return;
        }
        let pool = self.vm.asid_pools[index / 512].pool;
        // SAFETY: 非空池指针来自全局登记；仅清理与当前根一致的项目。
        unsafe {
            (*pool).roots[index % 512] = ptr::null_mut();
            #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
            {
                arch::tlb_invalidate_asid(identifier);
            }
        }
    }

    pub(crate) unsafe fn finalise_vm<C: KernelConfig>(
        &mut self,
        _slot: *mut CapabilitySlot,
        cap: &RawCap,
        final_cap: bool,
    ) -> Result<(), InvocationError> {
        // SAFETY: MDB 只在对象仍保活时调用，最后一份能力负责撤销全局登记。
        unsafe {
            // 内部 VSpace 槽可随撤销而清空，删除 ASID 池也会使根表登记失效。
            // 返回用户态前须按仍有效的能力重新选择 TTBR0。
            match cap.kind() {
                Some(CapabilityKind::Frame) => {
                    self.unmap_frame(FrameCap::unchecked_from(cap));
                },
                Some(CapabilityKind::PageTable) if final_cap => {
                    self.unmap_page_table(cap);
                },
                Some(CapabilityKind::VSpace) => {
                    self.syscall.restore_registers = true;
                    if final_cap {
                        self.delete_asid(cap.mapping().asid(), cap.pointer::<u64>());
                    }
                },
                Some(CapabilityKind::AsidPool) => {
                    let Some(cap) = AsidPoolCap::try_from_configured(cap) else { return Ok(()) };
                    self.syscall.restore_registers = true;
                    if !final_cap {
                        return Ok(());
                    }
                    let base = arch::word_to_usize(cap.base());
                    if base >= 1usize << C::ASID_BITS || !base.is_multiple_of(512) {
                        return Err(invalid_cap(0));
                    }
                    let pool = cap.pool();
                    let pool_index = base / 512;
                    let entry = &self.vm.asid_pools[pool_index];
                    if entry.pool == pool {
                        for index in 0..entry.initialized {
                            let root = (*pool).roots[index];
                            if !root.is_null() {
                                let identifier = (base + index).truncate();
                                self.delete_asid(identifier, root);
                            }
                        }
                        self.vm.asid_pools[pool_index] = AsidPoolEntry::EMPTY;
                    }
                },
                _ => {},
            }
        }
        Ok(())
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
