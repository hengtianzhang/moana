// SPDX-License-Identifier: Apache-2.0
//! 四级页表遍历、映射记录及 ASID 生命周期。

use core::ptr;

use moa_boot::USER_STACK_TOP as USER_TOP;
use moa_types::newtype;
use moa_uapi::{
    AsidControlOp, AsidPoolOp, CapRights, ErrorCode, FrameOp, LookupError, PageTableOp, VSpaceOp,
    VmAttributes,
};

use super::{AsidPool, AsidPoolEntry, FrameCap};
use crate::arch;
use crate::arch::Descriptor;
use crate::config::KernelConfig;
use crate::kernel::{CapabilityKind, CapabilitySlot, KernelState, RawCap};
use crate::syscall::{Invocation, InvocationError};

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
unsafe fn walk(root: *mut u64, address: u64, offset: u64, stop: u32) -> Walk {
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
            table = entry.output().wrapping_add(offset) as *mut u64;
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
    pub(crate) unsafe fn invoke_vm<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        request: &Invocation,
    ) -> Result<(), InvocationError> {
        // SAFETY: dispatch 保证调用槽有效，各方法独立校验其消息布局。
        unsafe {
            let cap = &(*request.slot).cap;
            match cap.kind() {
                Some(CapabilityKind::PageTable) => self.invoke_page_table::<RAM_BASE>(request),
                Some(CapabilityKind::VSpace) => self.invoke_vspace::<C, RAM_BASE>(request, cap),
                Some(CapabilityKind::AsidControl) => self.configure_asid_pool::<C>(request),
                Some(CapabilityKind::AsidPool) => self.assign_asid::<C>(request, cap),
                _ => Err(InvocationError::new(ErrorCode::IllegalOperation)),
            }
        }
    }

    /// 单条缓存行的操作有界，沿用当前预算截止点及完整的页表权限检查。
    pub(crate) unsafe fn fast_cache_line<C: KernelConfig, const RAM_BASE: u64>(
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
                self.invoke_frame::<C, RAM_BASE>(&request).is_ok()
            } else {
                self.invoke_vspace::<C, RAM_BASE>(&request, target).is_ok()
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

    /// 验证指定的可写 Frame 能力和目标地址的可执行映射对应同一段私有 RAM。
    pub(super) fn debug_instruction<const RAM_BASE: u64>(
        &self,
        vspace: &RawCap,
        frame: &RawCap,
        address: u64,
    ) -> Result<*mut u32, InvocationError> {
        let frame = FrameCap::try_from_raw(frame).ok_or_else(|| invalid_cap(1))?;
        let mapping = frame.mapping();
        if frame.is_device()
            || !frame.rights().contains(CapRights::READ | CapRights::WRITE)
            || mapping.asid() != vspace.mapping().asid()
        {
            return Err(invalid_cap(1));
        }
        let root = self.validate_vspace(vspace, 1)?;
        let offset = address.wrapping_sub(mapping.vaddr());
        let size = 1 << frame.size_bits();
        let physical = frame.physical();
        if offset >= size
            || !self.topology.private_ram.iter().any(|range| {
                physical >= range.start.value() && physical + size <= range.end.value()
            })
        {
            return Err(invalid_cap(1));
        }
        // SAFETY: 根表已核对登记，address 来自已对齐的调试请求。
        let found = unsafe { walk(root, address, RAM_BASE, 12) };
        if !found.leaf()
            || u64::from(found.bits) != frame.size_bits()
            || found.entry.output() != physical
            || !found.entry.user_code()
        {
            return Err(invalid_cap(1));
        }
        Ok((physical + offset + RAM_BASE) as *mut u32)
    }

    /// 命中软件断点时，再核对当前指令映射仍指向安装断点的物理位置。
    pub(super) fn debug_code_matches<const RAM_BASE: u64>(
        &self,
        vspace: &RawCap,
        address: u64,
        instruction: *mut u32,
    ) -> bool {
        let Ok(root) = self.validate_vspace(vspace, 1) else { return false };
        // SAFETY: 根表已核对登记，只读取当前用户 PC 对应的描述符。
        let found = unsafe { walk(root, address, RAM_BASE, 12) };
        let offset = address & ((1 << found.bits) - 1);
        found.leaf()
            && found.entry.user_code()
            && found.entry.output() + offset + RAM_BASE == instruction as u64
    }

    pub(crate) unsafe fn invoke_frame<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        request: &Invocation,
    ) -> Result<(), InvocationError> {
        let operation = FrameOp::try_from(request.label)
            .ok_or(InvocationError::new(ErrorCode::IllegalOperation))?;
        // SAFETY: 分发已确认目标为 Frame，各分支独立校验参数。
        unsafe {
            let cap = FrameCap::from_raw_unchecked(&(*request.slot).cap);
            match operation {
                FrameOp::Map => self.map_frame::<RAM_BASE>(request),
                FrameOp::Unmap => {
                    self.unmap_frame::<RAM_BASE>(cap);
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
                    let found = walk(root, address, RAM_BASE, 12);
                    if !found.leaf()
                        || u64::from(found.bits) != cap.size_bits()
                        || found.entry.output() != cap.physical()
                    {
                        return Err(invalid_cap(0));
                    }
                    self.maintain_cache::<C, RAM_BASE>(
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

    unsafe fn map_frame<const RAM_BASE: u64>(
        &mut self,
        request: &Invocation,
    ) -> Result<(), InvocationError> {
        request.require(3, 1)?;
        // SAFETY: 长度已验证；页表根必须与 ASID 登记匹配才会执行遍历和修改。
        unsafe {
            let cap = FrameCap::from_raw_unchecked(&(*request.slot).cap);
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
            let found = walk(root, address, RAM_BASE, bits);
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

    unsafe fn unmap_frame<const RAM_BASE: u64>(&mut self, cap: &FrameCap) {
        let Ok(root) = self.root_for_asid(cap.mapping().asid()) else {
            return;
        };
        // SAFETY: ASID 根有效；仅移除大小、物理地址同时匹配的叶描述符。
        unsafe {
            let found = walk(root, cap.mapping().vaddr(), RAM_BASE, 12);
            if found.leaf()
                && u64::from(found.bits) == cap.size_bits()
                && found.entry.output() == cap.physical()
            {
                found.clear(cap.mapping().asid(), cap.mapping().vaddr());
            }
        }
    }

    unsafe fn invoke_page_table<const RAM_BASE: u64>(
        &mut self,
        request: &Invocation,
    ) -> Result<(), InvocationError> {
        let operation = PageTableOp::try_from(request.label)
            .ok_or(InvocationError::new(ErrorCode::IllegalOperation))?;
        // SAFETY: 参数长度校验先于读取，提交前验证 ASID、页表路径和最终能力状态。
        unsafe {
            let cap = &(*request.slot).cap;
            if operation == PageTableOp::Unmap {
                if !Self::final_cap(request.slot) {
                    return Err(InvocationError::new(ErrorCode::RevokeFirst));
                }
                self.unmap_page_table::<RAM_BASE>(cap);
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
            let found = walk(root, address, RAM_BASE, 12);
            if found.bits == 12 || found.entry.valid() {
                return Err(InvocationError::new(ErrorCode::DeleteFirst));
            }
            let physical = cap.pointer::<u64>() as u64 - RAM_BASE;
            install_entry(found.slot, Descriptor::table(physical));
            let base = moa_align::align_down(address, 1u64 << found.bits);
            (*request.slot).cap = cap.with_mapping(Mapping::new(vspace.mapping().asid(), base));
            Ok(())
        }
    }

    unsafe fn unmap_page_table<const RAM_BASE: u64>(&mut self, cap: &RawCap) {
        // SAFETY: cap 保活表存储；ASID 不存在时旧记录失效，不能修改其他地址空间。
        unsafe {
            if let Ok(root) = self.root_for_asid(cap.mapping().asid()) {
                let address = cap.mapping().vaddr();
                let physical = cap.pointer::<u64>() as u64 - RAM_BASE;
                for stop in [39, 30, 21] {
                    let found = walk(root, address, RAM_BASE, stop);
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

    unsafe fn invoke_vspace<C: KernelConfig, const RAM_BASE: u64>(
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
            let found = walk(root, start, RAM_BASE, 12);
            if !found.leaf() {
                return Ok(());
            }
            let size = 1u64 << found.bits;
            let base = moa_align::align_down(start, size);
            if end > base + size {
                return Err(InvocationError::range(base, base + size - 1));
            }
            self.maintain_cache::<C, RAM_BASE>(
                operation,
                &found,
                root,
                cap.mapping().asid(),
                start,
                end,
            )
        }
    }

    unsafe fn maintain_cache<C: KernelConfig, const RAM_BASE: u64>(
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
            let ttbr = arch::ttbr0_value((root as u64) - RAM_BASE, asid);
            let needs_va = operation != FrameOp::UnifyInstruction
                || !(C::CPU_CAP.has_cache_idc && C::CPU_CAP.has_cache_dic);
            let switch = needs_va && ttbr != self.context.active_ttbr0;
            // SAFETY: ASID、根表和整段叶映射已核验。本核在异常屏蔽期间完成维护并恢复 TTBR0。
            unsafe {
                if switch {
                    arch::switch_ttbr0(ttbr);
                }
                maintain();
                if switch {
                    arch::switch_ttbr0(self.context.active_ttbr0);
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
            let cap = request
                .unconfigured_cap(CapabilityKind::UnconfiguredAsidPool, CapabilityKind::AsidPool)?;
            let pool_index = self.vm.asid_pools[..(1usize << C::ASID_BITS).div_ceil(512)]
                .iter()
                .position(|entry| entry.pool.is_null())
                .ok_or(InvocationError::new(ErrorCode::DeleteFirst))?;
            let pool = cap.pointer::<AsidPool>();
            let base = (pool_index * 512) as u64;
            let cap =
                RawCap::new(CapabilityKind::AsidPool, pool as u64, base, CapRights::ALL, 12, false);
            (*request.extra[0]).cap = cap;
            self.vm.asid_pools[pool_index] = AsidPoolEntry { pool, initialized: 1 };
            Ok(())
        }
    }

    unsafe fn assign_asid<C: KernelConfig>(
        &mut self,
        request: &Invocation,
        cap: &RawCap,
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
            let base = arch::word_to_usize(cap.data());
            if base >= 1usize << C::ASID_BITS || !base.is_multiple_of(512) {
                return Err(invalid_cap(0));
            }
            let entry = &mut self.vm.asid_pools[base / 512];
            if entry.pool.is_null() {
                return Err(failed_lookup(0));
            }
            if entry.pool != cap.pointer::<AsidPool>() {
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

    pub(crate) unsafe fn finalise_vm<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        _slot: *mut CapabilitySlot,
        cap: &RawCap,
        final_cap: bool,
    ) -> Result<(), InvocationError> {
        // SAFETY: MDB 只在对象仍保活时调用，最后一份能力负责撤销全局登记。
        unsafe {
            // 内部 VSpace 槽可随撤销而清空，删除 ASID 池也会使根表登记失效。
            // 返回用户态前须按仍有效的能力重新选择 TTBR0。
            if matches!(cap.kind(), Some(CapabilityKind::VSpace | CapabilityKind::AsidPool)) {
                self.syscall.restore_registers = true;
            }
            match cap.kind() {
                Some(CapabilityKind::Frame) => {
                    self.unmap_frame::<RAM_BASE>(FrameCap::from_raw_unchecked(cap));
                },
                Some(CapabilityKind::PageTable) if final_cap => {
                    self.unmap_page_table::<RAM_BASE>(cap);
                },
                Some(CapabilityKind::VSpace) if final_cap => {
                    self.delete_asid(cap.mapping().asid(), cap.pointer::<u64>());
                },
                Some(CapabilityKind::AsidPool) if final_cap => {
                    let base = arch::word_to_usize(cap.data());
                    if base >= 1usize << C::ASID_BITS || !base.is_multiple_of(512) {
                        return Err(invalid_cap(0));
                    }
                    let pool = cap.pointer::<AsidPool>();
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
    mod config {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/board.rs"));
    }

    use core::ptr;

    use config::TestBoard;
    use moa_sizes::Sizes;
    use moa_uapi::{CapRights, ErrorCode, FrameOp, PageTableOp, VmAttributes};

    use super::{
        AsidPool, AsidPoolEntry, CapabilityKind, CapabilitySlot, Descriptor, FrameCap, Invocation,
        Mapping, RawCap, user_range, walk,
    };
    use crate::kernel::KernelState;
    use crate::object::Tcb;

    #[repr(C, align(4096))]
    struct Table([u64; 512]);

    impl Table {
        const fn new() -> Self {
            Self([0; 512])
        }

        fn pointer(&mut self) -> *mut u64 {
            self.0.as_mut_ptr()
        }

        const fn set(&mut self, index: usize, entry: u64) {
            self.0[index] = entry;
        }
    }

    fn request(thread: &mut Tcb, slot: &mut CapabilitySlot, label: u64) -> Invocation {
        Invocation {
            thread: ptr::from_mut(thread),
            slot: ptr::from_mut(slot),
            label,
            length: 3,
            extra: [ptr::null_mut(); 3],
            extra_count: 0,
        }
    }

    #[test]
    fn user_range_accepts_the_exclusive_address_limit() {
        assert!(user_range(0x50000000, 0x50001000));
        assert!(user_range(0x3ffff000, 0x40001000));
        assert!(user_range((1 << 48) - 4096, 1 << 48));
        assert!(!user_range((1 << 48) - 4096, (1 << 48) + 4096));
        assert!(user_range(0x09000000, 0x09001000));
    }

    #[test]
    fn walk_follows_tables_and_stops_at_missing_or_block() {
        let mut root = Table::new();
        let mut first = Table::new();
        let mut second = Table::new();
        let mut third = Table::new();
        root.set(0, first.pointer() as u64 | 3);
        first.set(0, second.pointer() as u64 | 3);
        second.set(0, third.pointer() as u64 | 3);
        // SAFETY: 四张对齐页表存活到测试结束，所有表指针均来自这些数组。
        unsafe {
            let found = walk(root.pointer(), 0x1000, 0, 12);
            assert_eq!(found.bits, 12);
            assert!(!found.leaf());
            third.set(
                1,
                Descriptor::user(0x60001000, 12, CapRights::ALL, VmAttributes::DEFAULT)
                    .unwrap()
                    .value(),
            );
            let found = walk(root.pointer(), 0x1000, 0, 12);
            assert!(found.leaf());
            assert!(found.entry.user_writable());
            assert_eq!(found.entry.output(), 0x60001000);
            second.set(
                0,
                Descriptor::user(0x60000000, 21, CapRights::READ, VmAttributes::DEFAULT)
                    .unwrap()
                    .value(),
            );
            assert_eq!(walk(root.pointer(), 0x1000, 0, 12).bits, 21);
            first.set(0, 0);
            assert_eq!(walk(root.pointer(), 0x1000, 0, 12).bits, 30);
        }
    }

    #[test]
    fn replaced_frame_stale_unmap_preserves_new_leaf() {
        let mut root = Table::new();
        let mut first = Table::new();
        let mut second = Table::new();
        let mut third = Table::new();
        root.set(0, first.pointer() as u64 | 3);
        first.set(0, second.pointer() as u64 | 3);
        second.set(0, third.pointer() as u64 | 3);
        let mut pool = AsidPool { roots: [ptr::null_mut(); _] };
        pool.roots[1] = root.pointer();
        let mut kernel = KernelState::test_storage();
        kernel.vm.asid_pools[0] = AsidPoolEntry { pool: ptr::from_mut(&mut pool), initialized: 2 };
        let mut thread = Tcb::STOPPED;
        thread.frame.user.x[2] = u64::SZ_4K;
        thread.frame.user.x[3] = CapRights::ALL.value();
        // SAFETY: VSpace 和能力槽的地址稳定，物理地址只用于描述符，不在宿主解引用。
        unsafe {
            let space = RawCap::new(
                CapabilityKind::VSpace,
                root.pointer() as u64,
                Mapping::new(1, 0).value(),
                CapRights::ALL,
                12,
                false,
            );
            let mut vspace = CapabilitySlot::new(space);
            let old = FrameCap::new_frame(0x60000000, Mapping::NONE, CapRights::ALL, 12, false);
            let new = FrameCap::new_frame(0x60001000, Mapping::NONE, CapRights::ALL, 12, false);
            let new_address = new.physical();
            let mut old_slot = CapabilitySlot::new(old.into_raw());
            let mut new_slot = CapabilitySlot::new(new.into_raw());
            let mut invocation = request(&mut thread, &mut old_slot, FrameOp::Map.value());
            invocation.extra[0] = ptr::from_mut(&mut vspace);
            invocation.extra_count = 1;
            kernel.invoke_frame::<TestBoard, 0>(&invocation).unwrap();
            assert_eq!(old_slot.cap.mapping().vaddr(), u64::SZ_4K);
            assert_eq!(old_slot.cap.mapping().asid(), 1);
            invocation.slot = ptr::from_mut(&mut new_slot);
            kernel.invoke_frame::<TestBoard, 0>(&invocation).unwrap();
            assert_eq!(Descriptor::from(third.0[1]).output(), new_address);
            invocation.slot = ptr::from_mut(&mut old_slot);
            invocation.label = FrameOp::CleanData.value();
            (*invocation.thread).frame.user.x[2] = 0;
            (*invocation.thread).frame.user.x[3] = 64;
            assert_eq!(
                kernel.invoke_frame::<TestBoard, 0>(&invocation).unwrap_err().code(),
                ErrorCode::InvalidCapability
            );
            invocation.label = FrameOp::Unmap.value();
            kernel.invoke_frame::<TestBoard, 0>(&invocation).unwrap();
            assert_eq!(old_slot.cap.data(), 0);
            assert_eq!(Descriptor::from(third.0[1]).output(), new_address);
            kernel
                .finalise_vm::<TestBoard, 0>(ptr::from_mut(&mut new_slot), &new_slot.cap, false)
                .unwrap();
            assert_eq!(third.0[1], 0);
        }
    }

    #[test]
    fn page_table_detach_clears_entries_and_mapping_record() {
        let mut root = Table::new();
        let mut table = Table::new();
        let mut pool = AsidPool { roots: [ptr::null_mut(); _] };
        pool.roots[1] = root.pointer();
        let mut kernel = KernelState::test_storage();
        kernel.vm.asid_pools[0] = AsidPoolEntry { pool: ptr::from_mut(&mut pool), initialized: 2 };
        let mut thread = Tcb::STOPPED;
        // SAFETY: 表、能力槽和线程在整个调用期间稳定且独占。
        unsafe {
            let mut vspace = CapabilitySlot::new(RawCap::new(
                CapabilityKind::VSpace,
                root.pointer() as u64,
                Mapping::new(1, 0).value(),
                CapRights::ALL,
                12,
                false,
            ));
            let mut slot = CapabilitySlot::new(RawCap::new(
                CapabilityKind::PageTable,
                table.pointer() as u64,
                0,
                CapRights::ALL,
                12,
                false,
            ));
            let mut invocation = request(&mut thread, &mut slot, PageTableOp::Map.value());
            invocation.extra[0] = ptr::from_mut(&mut vspace);
            invocation.extra_count = 1;
            kernel.invoke_vm::<TestBoard, 0>(&invocation).unwrap();
            assert_eq!(Descriptor::from(root.0[0]).output(), table.pointer() as u64);
            table.0[100] = 0x60000001;
            invocation.label = PageTableOp::Unmap.value();
            kernel.invoke_vm::<TestBoard, 0>(&invocation).unwrap();
            assert_eq!(root.0[0], 0);
            assert!(table.0.iter().all(|entry| *entry == 0));
            assert_eq!(slot.cap.data(), 0);
        }
    }

    #[test]
    fn asid_finalisation_releases_both_registry_levels() {
        let mut first = Table::new();
        let mut second = Table::new();
        let mut pool = AsidPool { roots: [ptr::null_mut(); _] };
        // 未分配的槽可以包含上一次使用这张物理页时留下的数据。
        pool.roots[2] = first.pointer();
        pool.roots[511] = second.pointer();
        let mut kernel = KernelState::test_storage();
        kernel.vm.asid_pools[0] = AsidPoolEntry { pool: ptr::from_mut(&mut pool), initialized: 1 };
        let mut thread = Tcb::STOPPED;
        // SAFETY: 两张根表和池均对齐并存活到测试结束，所有能力由本测试独占。
        unsafe {
            let mut pool_slot = CapabilitySlot::new(RawCap::new(
                CapabilityKind::AsidPool,
                ptr::from_mut(&mut pool) as u64,
                0,
                CapRights::ALL,
                12,
                false,
            ));
            let mut first_slot = CapabilitySlot::new(RawCap::new(
                CapabilityKind::VSpace,
                first.pointer() as u64,
                0,
                CapRights::ALL,
                12,
                false,
            ));
            let mut second_slot = CapabilitySlot::new(RawCap::new(
                CapabilityKind::VSpace,
                second.pointer() as u64,
                0,
                CapRights::ALL,
                12,
                false,
            ));
            let mut invocation = request(&mut thread, &mut pool_slot, 1);
            invocation.extra_count = 1;
            invocation.extra[0] = ptr::from_mut(&mut first_slot);
            kernel.invoke_vm::<TestBoard, 0>(&invocation).unwrap();
            invocation.extra[0] = ptr::from_mut(&mut second_slot);
            pool.roots[2..256].fill(first.pointer());
            kernel.vm.asid_pools[0].initialized = 256;
            assert_eq!(
                kernel.invoke_vm::<TestBoard, 0>(&invocation).unwrap_err().code(),
                ErrorCode::DeleteFirst
            );
            assert_eq!(second_slot.cap.mapping().asid(), 0);
            assert!(pool.roots[0].is_null());
            assert_eq!(kernel.asid_root(2), first.pointer());
            assert!(kernel.asid_root(511).is_null());
            pool.roots[2] = ptr::null_mut();
            kernel.invoke_vm::<TestBoard, 0>(&invocation).unwrap();
            assert_eq!(first_slot.cap.mapping().asid(), 1);
            assert_eq!(second_slot.cap.mapping().asid(), 2);
            kernel.syscall.restore_registers = false;
            kernel
                .finalise_vm::<TestBoard, 0>(ptr::from_mut(&mut first_slot), &first_slot.cap, false)
                .unwrap();
            assert!(kernel.syscall.restore_registers);
            assert_eq!(kernel.asid_root(1), first.pointer());
            kernel.syscall.restore_registers = false;
            kernel
                .finalise_vm::<TestBoard, 0>(ptr::from_mut(&mut first_slot), &first_slot.cap, true)
                .unwrap();
            assert!(kernel.syscall.restore_registers);
            assert!(kernel.asid_root(1).is_null());
            assert!(pool.roots[1].is_null());
            assert_eq!(kernel.asid_root(2), second.pointer());
            kernel.syscall.restore_registers = false;
            kernel
                .finalise_vm::<TestBoard, 0>(ptr::from_mut(&mut pool_slot), &pool_slot.cap, true)
                .unwrap();
            assert!(kernel.syscall.restore_registers);
            assert!(kernel.asid_root(2).is_null());
            assert!(pool.roots[2].is_null());
            assert!(kernel.vm.asid_pools[0].pool.is_null());
            assert_eq!(kernel.vm.asid_pools[0].initialized, 0);
            assert_eq!(pool.roots[511], second.pointer());
            assert_eq!(
                kernel.validate_vspace(&second_slot.cap, 0).unwrap_err().code(),
                ErrorCode::FailedLookup
            );
        }
    }
}
