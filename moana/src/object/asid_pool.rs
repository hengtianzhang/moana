// SPDX-License-Identifier: Apache-2.0
//! ASID 池及其登记项。

use core::{ptr, slice};

use moa_sizes::Sizes;
use moa_uapi::{AsidPoolOp, CapRights, ErrorCode, PhysAddr};

use super::VSpaceCap;
use crate::arch;
use crate::config::KernelConfig;
use crate::kernel::{Cap, CapabilityKind, KernelState, RawCap, failed_lookup, invalid_cap};
use crate::syscall::{Invocation, InvocationError};

const ROOTS_PER_POOL: usize = 512;
const MAX_ASID_POOLS: usize = (1 << u16::BITS) / ROOTS_PER_POOL;

#[derive(Debug)]
#[repr(C, align(4096))]
pub(crate) struct AsidPool {
    roots: [*mut u64; ROOTS_PER_POOL],
}

pub(crate) type AsidPoolCap = Cap<{ CapabilityKind::AsidPool }>;

impl AsidPoolCap {
    const CONFIGURED_BIT: u8 = 1 << 6;

    /// # Safety
    /// 物理地址须指向独占且对齐的 ASID 池。
    pub(crate) const unsafe fn new_unconfigured(physical: PhysAddr) -> Self {
        // SAFETY: 调用方保证后备对象有效，ASID 池尚未登记。
        unsafe { Self::new_with_rights_phys(CapRights::ALL, physical) }
    }

    /// # Safety
    /// 物理地址须指向本核已登记的池，base 须与登记的 ASID 范围一致。
    pub(crate) const unsafe fn new_pool(physical: PhysAddr, base: u64) -> Self {
        // SAFETY: 调用方保证池地址和 ASID 范围已经登记。
        unsafe { Self::new(CapRights::ALL, Self::CONFIGURED_BIT, physical, base) }
    }

    #[inline(always)]
    const fn is_configured(&self) -> bool {
        self.meta_private() & Self::CONFIGURED_BIT != 0
    }

    #[inline(always)]
    pub(crate) const fn try_from_configured(raw: &RawCap) -> Option<&Self> {
        match Self::checked_from(raw) {
            Some(cap) if cap.is_configured() => Some(cap),
            _ => None,
        }
    }

    const fn pool(&self) -> *mut AsidPool {
        self.as_raw().pointer()
    }

    const fn base(&self) -> u64 {
        self.as_raw().data()
    }
}

/// 已登记的 ASID 池。只有前 initialized 个根槽可以读取。
#[derive(Clone, Copy, Debug)]
struct AsidPoolEntry {
    pool: *mut AsidPool,
    initialized: usize,
}

impl AsidPoolEntry {
    const EMPTY: Self = Self { pool: ptr::null_mut(), initialized: 0 };

    /// 先复用已释放的 ASID，再扩展已初始化的前缀。
    unsafe fn assign(&mut self, first: usize, end: usize, root: *mut u64) -> Option<usize> {
        // SAFETY: 调用者已验证池的身份，end 不超过其容量。未发布的槽只写不读。
        unsafe {
            let roots = self.pool.cast::<*mut u64>();
            let used = slice::from_raw_parts(roots, self.initialized.min(end));
            if let Some(index) = used.get(first..)?.iter().position(|entry| entry.is_null()) {
                let index = first + index;
                roots.add(index).write(root);
                return Some(index);
            }
            if self.initialized >= end {
                return None;
            }
            let index = self.initialized;
            roots.add(index).write(root);
            self.initialized += 1;
            Some(index)
        }
    }
}

const _: () = assert!(size_of::<AsidPool>() == usize::SZ_4K);

/// 本核的 ASID 池登记表，按 ASID 高位索引池。
#[derive(Debug)]
#[repr(transparent)]
pub(crate) struct AsidTable([AsidPoolEntry; MAX_ASID_POOLS]);

impl AsidTable {
    pub(crate) const fn new() -> Self {
        Self([AsidPoolEntry::EMPTY; MAX_ASID_POOLS])
    }

    /// # Safety
    /// 启动时调用。池的存储已清零，池和根页表由本核保活。
    pub(crate) unsafe fn register_initial(
        &mut self,
        pool: *mut AsidPool,
        identifier: u16,
        root: *mut u64,
    ) {
        let index = usize::from(identifier);
        let offset = index % ROOTS_PER_POOL;
        // SAFETY: 初始池属于本核，发布登记前先写入根槽。
        unsafe { (*pool).roots[offset] = root };
        self.0[index / ROOTS_PER_POOL] = AsidPoolEntry { pool, initialized: offset + 1 };
    }

    fn register<C: KernelConfig>(&mut self, cap: &AsidPoolCap) -> Result<u64, InvocationError> {
        if cap.is_configured() {
            return Err(InvocationError::new(ErrorCode::IllegalOperation));
        }
        let pool_index = self.0[..(1usize << C::ASID_BITS).div_ceil(ROOTS_PER_POOL)]
            .iter()
            .position(|entry| entry.pool.is_null())
            .ok_or(InvocationError::new(ErrorCode::DeleteFirst))?;
        self.0[pool_index] = AsidPoolEntry { pool: cap.pool(), initialized: 1 };
        Ok((pool_index * ROOTS_PER_POOL) as u64)
    }

    #[inline]
    pub(crate) fn root(&self, identifier: u16) -> *mut u64 {
        let index = usize::from(identifier);
        let entry = &self.0[index / ROOTS_PER_POOL];
        if index % ROOTS_PER_POOL >= entry.initialized {
            return ptr::null_mut();
        }
        // SAFETY: 池登记期间由本核保活，根槽仅在分配、撤销 ASID 时更新。
        unsafe { (*entry.pool).roots[index % ROOTS_PER_POOL] }
    }

    pub(super) unsafe fn delete_root(&mut self, identifier: u16, root: *mut u64) {
        let index = usize::from(identifier);
        if identifier == 0 || self.root(identifier) != root {
            return;
        }
        let pool = self.0[index / ROOTS_PER_POOL].pool;
        // SAFETY: 非空池指针来自全局登记；仅清理与当前根一致的项目。
        unsafe {
            (*pool).roots[index % ROOTS_PER_POOL] = ptr::null_mut();
            #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
            {
                arch::tlb_invalidate_asid(identifier);
            }
        }
    }

    unsafe fn assign<C: KernelConfig>(
        &mut self,
        cap: &AsidPoolCap,
        root: *mut u64,
    ) -> Result<u16, InvocationError> {
        let base = arch::word_to_usize(cap.base());
        if base >= 1usize << C::ASID_BITS || !base.is_multiple_of(ROOTS_PER_POOL) {
            return Err(invalid_cap(0));
        }
        let entry = &mut self.0[base / ROOTS_PER_POOL];
        if entry.pool.is_null() {
            return Err(failed_lookup(0));
        }
        if entry.pool != cap.pool() {
            return Err(invalid_cap(0));
        }
        let first = usize::from(base == 0);
        let end = ((1usize << C::ASID_BITS) - base).min(ROOTS_PER_POOL);
        // SAFETY: 池的身份和可分配 ASID 范围已经校验。
        let available = unsafe { entry.assign(first, end, root) }
            .ok_or(InvocationError::new(ErrorCode::DeleteFirst))?;
        Ok((base + available).truncate())
    }

    unsafe fn unregister<C: KernelConfig>(
        &mut self,
        cap: &AsidPoolCap,
    ) -> Result<(), InvocationError> {
        let base = arch::word_to_usize(cap.base());
        if base >= 1usize << C::ASID_BITS || !base.is_multiple_of(ROOTS_PER_POOL) {
            return Err(invalid_cap(0));
        }
        let pool = cap.pool();
        let pool_index = base / ROOTS_PER_POOL;
        let entry = &self.0[pool_index];
        if entry.pool == pool {
            // SAFETY: 仅访问仍登记在本核的池以及已初始化的根槽。
            unsafe {
                for index in 0..entry.initialized {
                    let root = (*pool).roots[index];
                    if !root.is_null() {
                        self.delete_root((base + index).truncate(), root);
                    }
                }
            }
            self.0[pool_index] = AsidPoolEntry::EMPTY;
        }
        Ok(())
    }
}

impl KernelState {
    /// 配置附带的 ASID 池并在原槽发布。
    pub(super) unsafe fn configure_asid_pool<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<(), InvocationError> {
        request.require(0, 1)?;
        // SAFETY: Retype 已分配对齐的池。未配置时能力没有副本，可原地启用。
        unsafe {
            let cap: &AsidPoolCap = request.typed_cap(0)?;
            let base = self.vm.asids.register::<C>(cap)?;
            let physical = cap.as_raw().physical_address();
            (*request.extra[0]).cap = AsidPoolCap::new_pool(physical, base).into_raw();
        }
        Ok(())
    }

    pub(crate) unsafe fn invoke_asid_pool<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<(), InvocationError> {
        // SAFETY: dispatch 保证调用槽有效。
        let raw = unsafe { &(*request.slot).cap };
        let cap = AsidPoolCap::try_from_configured(raw)
            .ok_or(InvocationError::new(ErrorCode::IllegalOperation))?;
        if AsidPoolOp::try_from(request.label) != Some(AsidPoolOp::Assign) {
            return Err(InvocationError::new(ErrorCode::IllegalOperation));
        }
        request.require(0, 1)?;
        // SAFETY: 附带槽已校验，分配前检查池身份和 VSpace 状态。
        unsafe {
            let vspace = VSpaceCap::checked_from(request.cap(0)).ok_or(invalid_cap(1))?;
            if vspace.mapping().asid() != 0 {
                return Err(invalid_cap(1));
            }
            let identifier = self.vm.asids.assign::<C>(cap, vspace.as_raw().pointer())?;
            (*request.extra[0]).cap = vspace.with_asid(identifier);
        }
        Ok(())
    }

    pub(crate) unsafe fn finalise_asid_pool<C: KernelConfig>(
        &mut self,
        cap: &AsidPoolCap,
        final_cap: bool,
    ) -> Result<(), InvocationError> {
        // 删除 ASID 池可使根表登记失效，返回用户态时须重新选择 TTBR0。
        self.syscall.restore_registers = true;
        if final_cap {
            // SAFETY: 最后一份能力仍保活 ASID 池。
            unsafe { self.vm.asids.unregister::<C>(cap)? };
        }
        Ok(())
    }
}
