// SPDX-License-Identifier: Apache-2.0
//! ASID 池及其登记项。

use core::{iter, ptr, slice};

use moa_uapi::{AsidControlOp, AsidPoolOp, CapRights, ErrorCode, PhysAddr};

use super::VSpaceCap;
use crate::arch;
use crate::config::KernelConfig;
use crate::kernel::{Cap, CapabilityKind, KernelState, RawCap};
use crate::syscall::{Invocation, InvocationError, Result, failed_lookup, invalid_cap};

const ROOTS_PER_POOL: usize = arch::word_to_usize(AsidControlOp::POOL_SIZE) / size_of::<*mut u64>();
const WORD_BITS: usize = u64::BITS as usize;
const WORDS_PER_POOL: usize = ROOTS_PER_POOL / WORD_BITS;

const fn asid_count<C: KernelConfig>() -> usize {
    1usize << C::ASID_BITS
}

const fn asid_pool_count<C: KernelConfig>() -> usize {
    asid_count::<C>().div_ceil(ROOTS_PER_POOL)
}

const fn asid_pool_words<C: KernelConfig>() -> usize {
    let words = asid_count::<C>() / WORD_BITS;
    if words < WORDS_PER_POOL { words } else { WORDS_PER_POOL }
}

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
    pub(crate) const unsafe fn new_unregistered(physical: PhysAddr) -> Self {
        // SAFETY: 调用方保证后备对象有效，ASID 池尚未登记。
        unsafe { Self::new_with_rights_phys(CapRights::NONE, physical) }
    }

    /// # Safety
    /// 物理地址须指向本核已登记的池，base 须与登记的 ASID 范围一致。
    pub(crate) const unsafe fn new_registered(physical: PhysAddr, base: u64) -> Self {
        // SAFETY: 调用方保证池地址和 ASID 范围已经登记。
        unsafe { Self::new(CapRights::NONE, Self::CONFIGURED_BIT, physical, base) }
    }

    #[inline(always)]
    const fn is_configured(&self) -> bool {
        self.meta_private() & Self::CONFIGURED_BIT != 0
    }

    #[inline(always)]
    pub(crate) const fn checked_from_registered(raw: &RawCap) -> Option<&Self> {
        match Self::checked_from(raw) {
            Some(cap) if cap.is_configured() => Some(cap),
            _ => None,
        }
    }

    const fn pool<C: KernelConfig>(&self) -> *mut AsidPool {
        self.as_raw().pointer::<C, _>()
    }

    const fn asid_base<C: KernelConfig>(&self) -> usize {
        if asid_pool_count::<C>() == 1 { 0 } else { arch::word_to_usize(self.as_raw().data()) }
    }
}

/// ASID 池指针及两级空闲位图。置位表示可分配。
#[derive(Debug)]
#[repr(C)]
struct AsidPoolEntry {
    pool: *mut AsidPool,
    free_slots: [u64; WORDS_PER_POOL],
    free_groups: u8,
}

impl AsidPoolEntry {
    const EMPTY: Self =
        Self { pool: ptr::null_mut(), free_slots: [0; WORDS_PER_POOL], free_groups: 0 };

    fn new(pool: *mut AsidPool, words: usize, first_pool: bool) -> Self {
        let mut free_slots = [0; WORDS_PER_POOL];
        free_slots[..words].fill(u64::MAX);
        if first_pool {
            free_slots[0] &= !1;
        }
        Self { pool, free_slots, free_groups: u8::MAX >> (u8::BITS as usize - words) }
    }

    const fn occupy(&mut self, group: usize, bit: usize) {
        self.free_slots[group] &= !(1 << bit);
        if self.free_slots[group] == 0 {
            self.free_groups &= !(1 << group);
        }
    }

    const fn release(&mut self, offset: usize) {
        let group = offset / WORD_BITS;
        self.free_slots[group] |= 1 << (offset % WORD_BITS);
        self.free_groups |= 1 << group;
    }

    /// 分配编号最小的空闲 ASID。
    unsafe fn assign(&mut self, root: *mut u64) -> Option<usize> {
        if self.free_groups == 0 {
            return None;
        }
        let group = self.free_groups.trailing_zeros() as usize;
        let bit = self.free_slots[group].trailing_zeros() as usize;
        let offset = group * WORD_BITS + bit;
        self.occupy(group, bit);
        // SAFETY: 两级位图只标记已登记池中可分配的空闲槽。
        unsafe { (*self.pool).roots[offset] = root };
        Some(offset)
    }
}

const _: () = assert!(size_of::<AsidPool>() as u64 == AsidControlOp::POOL_SIZE);
const _: () = assert!(WORDS_PER_POOL == u8::BITS as usize);

/// 本核的 ASID 池登记表，启动时按配置的 ASID 位宽分配。
#[derive(Debug)]
#[repr(transparent)]
pub(crate) struct AsidTable(&'static mut [AsidPoolEntry]);

impl AsidTable {
    pub(crate) const fn new() -> Self {
        Self(&mut [])
    }

    #[inline(always)]
    pub(crate) const fn storage_layout<C: KernelConfig>() -> (u64, u64) {
        let bytes = asid_pool_count::<C>() * size_of::<AsidPoolEntry>();
        (bytes as u64, align_of::<AsidPoolEntry>() as u64)
    }

    /// # Safety
    /// `storage` 须满足 `storage_layout`，并由本核独占、清零且常驻。
    #[inline(always)]
    pub(crate) const unsafe fn from_storage<C: KernelConfig>(storage: *mut u8) -> Self {
        // SAFETY: 调用方提供已清零的存储，表项的池指针和位图均可取零。
        Self(unsafe { slice::from_raw_parts_mut(storage.cast(), asid_pool_count::<C>()) })
    }

    /// # Safety
    /// 启动时调用。池的存储已清零，池和根页表由本核保活。
    #[moa_sec_macros::init]
    pub(crate) unsafe fn register_initial<C: KernelConfig>(
        &mut self,
        pool: *mut AsidPool,
        asid: u16,
        root: *mut u64,
    ) {
        let index = usize::from(asid);
        let offset = index % ROOTS_PER_POOL;
        // SAFETY: 初始池属于本核，发布登记前先写入根槽。
        unsafe { (*pool).roots[offset] = root };
        let pool_index = index / ROOTS_PER_POOL;
        let mut entry = AsidPoolEntry::new(pool, const { asid_pool_words::<C>() }, pool_index == 0);
        entry.occupy(offset / WORD_BITS, offset % WORD_BITS);
        self.0[pool_index] = entry;
    }

    fn register<C: KernelConfig>(&mut self, cap: &AsidPoolCap) -> Result<u64> {
        if cap.is_configured() {
            return Err(InvocationError::new(ErrorCode::IllegalOperation));
        }
        let pool_index = self
            .0
            .iter()
            .position(|entry| entry.pool.is_null())
            .ok_or(InvocationError::new(ErrorCode::DeleteFirst))?;
        self.0[pool_index] =
            AsidPoolEntry::new(cap.pool::<C>(), const { asid_pool_words::<C>() }, pool_index == 0);
        Ok((pool_index * ROOTS_PER_POOL) as u64)
    }

    /// 撤销整个池的登记并失效仍在占用的 ASID。
    ///
    /// # Safety
    /// `cap` 必须是由本表登记过的能力，仍保活池的存储。
    unsafe fn unregister<C: KernelConfig>(&mut self, cap: &AsidPoolCap) -> bool {
        let base = cap.asid_base::<C>();
        let pool_index = base / ROOTS_PER_POOL;
        // SAFETY: 能力的 base 由本表登记时写入，对应的表项下标始终有效。
        let entry = unsafe { self.0.get_unchecked_mut(pool_index) };
        if entry.pool != cap.pool::<C>() {
            return false;
        }
        let mut asids = entry.free_slots[..const { asid_pool_words::<C>() }]
            .iter()
            .enumerate()
            .flat_map(|(group, &free)| {
                let mut assigned = !free;
                if base == 0 && group == 0 {
                    assigned &= !1;
                }
                let group_base = base + group * WORD_BITS;
                iter::from_fn(move || {
                    if assigned == 0 {
                        return None;
                    }
                    let bit = assigned.trailing_zeros() as usize;
                    assigned &= assigned - 1;
                    Some((group_base + bit).truncate::<u16>())
                })
            });
        // SAFETY: 位图只枚举本核已分配的 ASID，登记在整批失效完成后撤销。
        unsafe { arch::tlb_invalidate_asids(&mut asids) };
        *entry = AsidPoolEntry::EMPTY;
        true
    }

    /// 查找 ASID 登记的根页表。没有登记时返回空指针。
    #[inline]
    pub(crate) fn lookup_root(&self, asid: u16) -> *mut u64 {
        let index = usize::from(asid);
        let Some(entry) = self.0.get(index / ROOTS_PER_POOL) else { return ptr::null_mut() };
        if entry.pool.is_null() {
            return ptr::null_mut();
        }
        // SAFETY: 池登记期间由本核保活，所有根槽在启动或 Retype 时清零。
        unsafe { (*entry.pool).roots[index % ROOTS_PER_POOL] }
    }

    /// 从指定池分配 ASID，并登记根页表。
    ///
    /// # Safety
    /// `cap` 必须是由本表登记过的能力，`root` 必须是存活的根页表。
    unsafe fn assign_root<C: KernelConfig>(
        &mut self,
        cap: &AsidPoolCap,
        root: *mut u64,
    ) -> Result<u16> {
        let base = cap.asid_base::<C>();
        // SAFETY: 能力的 base 由本表登记时写入，对应的表项下标始终有效。
        let entry = unsafe { self.0.get_unchecked_mut(base / ROOTS_PER_POOL) };
        if entry.pool.is_null() {
            return Err(failed_lookup(0));
        }
        if entry.pool != cap.pool::<C>() {
            return Err(invalid_cap(0));
        }
        // SAFETY: 已核对池的身份，位图只标记本池可分配的槽。
        let available =
            unsafe { entry.assign(root) }.ok_or(InvocationError::new(ErrorCode::DeleteFirst))?;
        Ok((base + available).truncate())
    }

    /// 移除与给定根页表匹配的登记，返回是否释放了该 ASID。
    pub(super) unsafe fn remove_root(&mut self, asid: u16, root: *mut u64) -> bool {
        let index = usize::from(asid);
        if asid == 0 {
            return false;
        }
        let Some(entry) = self.0.get_mut(index / ROOTS_PER_POOL) else { return false };
        if entry.pool.is_null() {
            return false;
        }
        let offset = index % ROOTS_PER_POOL;
        // SAFETY: 池已登记且由本核独占，只清理与能力指向同一根表的槽。
        unsafe {
            let pool = &mut *entry.pool;
            if pool.roots[offset] == root {
                pool.roots[offset] = ptr::null_mut();
                arch::tlb_invalidate_asid(asid);
                entry.release(offset);
                return true;
            }
        }
        false
    }
}

impl KernelState {
    /// 配置附带的 ASID 池并在原槽发布。
    pub(super) unsafe fn configure_asid_pool<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<()> {
        request.require(0, 1)?;
        // SAFETY: Retype 已分配对齐的池。未配置时能力没有副本，可原地启用。
        unsafe {
            let cap: &AsidPoolCap = request.typed_cap(0)?;
            let base = self.vm.asids.register::<C>(cap)?;
            let physical = cap.as_raw().physical_address();
            (*request.extra[0]).cap = AsidPoolCap::new_registered(physical, base).into_raw();
        }
        Ok(())
    }

    pub(crate) unsafe fn invoke_asid_pool<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<()> {
        // SAFETY: dispatch 保证调用槽有效。
        let raw = unsafe { &(*request.slot).cap };
        let cap = AsidPoolCap::checked_from_registered(raw)
            .ok_or(InvocationError::new(ErrorCode::IllegalOperation))?;
        if AsidPoolOp::try_from(request.label) != Some(AsidPoolOp::Assign) {
            return Err(InvocationError::new(ErrorCode::IllegalOperation));
        }
        request.require(0, 1)?;
        // SAFETY: 附带槽已校验，分配前检查池身份和 VSpace 状态。
        unsafe {
            let vspace = VSpaceCap::checked_from(request.cap(0)).ok_or(invalid_cap(1))?;
            if vspace.asid() != 0 {
                return Err(invalid_cap(1));
            }
            let asid = self.vm.asids.assign_root::<C>(cap, vspace.as_raw().pointer::<C, _>())?;
            (*request.extra[0]).cap = vspace.with_asid(asid);
        }
        Ok(())
    }

    pub(crate) unsafe fn finalise_asid_pool<C: KernelConfig>(
        &mut self,
        cap: &AsidPoolCap,
        final_cap: bool,
    ) {
        if final_cap {
            // SAFETY: 最后一份能力仍保活 ASID 池。实际撤销后须重新选择 TTBR0。
            self.syscall.restore_registers |= unsafe { self.vm.asids.unregister::<C>(cap) };
        }
    }
}

#[cfg(test)]
mod tests {
    use core::ptr;

    use super::{AsidPool, AsidPoolEntry, ROOTS_PER_POOL, WORD_BITS};

    #[test]
    fn exhaustion_and_reuse_across_bitmap_groups() {
        let mut marker = 0u64;
        let root = &raw mut marker;
        for (words, first_pool) in [(4, true), (8, false)] {
            let mut pool = AsidPool { roots: [ptr::null_mut(); ROOTS_PER_POOL] };
            let mut entry = AsidPoolEntry::new(&raw mut pool, words, first_pool);
            if first_pool {
                pool.roots[1] = root;
                entry.occupy(0, 1);
            }
            let end = words * WORD_BITS;
            // SAFETY: 池的所有槽均已初始化，且只由当前测试访问。
            unsafe {
                for offset in usize::from(first_pool) * 2..end {
                    assert_eq!(entry.assign(root), Some(offset));
                }
                assert_eq!(entry.assign(root), None);
                assert_eq!(pool.roots[0].is_null(), first_pool);
                assert!(pool.roots[end..].iter().all(|root| root.is_null()));

                for offset in [end - 1, WORD_BITS, WORD_BITS - 1] {
                    pool.roots[offset] = ptr::null_mut();
                    entry.release(offset);
                }
                for offset in [WORD_BITS - 1, WORD_BITS, end - 1] {
                    assert_eq!(entry.assign(root), Some(offset));
                    assert_eq!(pool.roots[offset], root);
                }
                assert_eq!(entry.assign(root), None);
            }
        }
    }
}
