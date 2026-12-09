// SPDX-License-Identifier: Apache-2.0
//! 每核地址空间状态、页表遍历和映射维护。

use core::ptr;

use moa_boot::{PAGE_SIZE, PGD_SIZE, PMD_SIZE, PT_ENTRIES, PUD_SIZE};
use moa_types::newtype;
use moa_uapi::{ErrorCode, FrameOp, PhysAddr};

use super::KernelState;
use crate::arch::{self, Descriptor};
use crate::config::KernelConfig;
use crate::object::AsidTable;
use crate::syscall::{InvocationError, Result, failed_lookup};

const LEVELS: [u32; 4] = [PGD_SIZE.ilog2(), PUD_SIZE.ilog2(), PMD_SIZE.ilog2(), PAGE_SIZE.ilog2()];

/// 本核的用户地址空间登记表和空映射。
#[derive(Debug)]
#[repr(C)]
pub(crate) struct VmState {
    pub(crate) asids: AsidTable,
    pub(crate) empty_mmu: u64,
}

impl VmState {
    pub(crate) const fn new() -> Self {
        Self { asids: AsidTable::new(), empty_mmu: 0 }
    }
}

newtype! {
    /// Frame 和 PageTable 能力的映射记录。ASID 为零表示未映射。
    pub(crate) struct Mapping(u64);
}

impl Mapping {
    pub(crate) const NONE: Self = Self::from(0);

    pub(crate) const fn new(asid: u16, address: u64) -> Self {
        Self::from((address << 16) | asid as u64)
    }

    pub(crate) const fn asid(self) -> u16 {
        (self.value() & 0xffff) as u16
    }

    pub(crate) const fn vaddr(self) -> u64 {
        self.value() >> 16
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Walk {
    pub(crate) slot: *mut u64,
    pub(crate) bits: u32,
    pub(crate) entry: Descriptor,
}

impl Walk {
    #[inline(always)]
    unsafe fn read(table: *mut u64, address: u64, bits: u32) -> Self {
        let index = arch::word_to_usize(address >> bits) & (PT_ENTRIES - 1);
        // SAFETY: table 指向存活的页表，index 在表内。
        unsafe {
            let slot = table.add(index);
            let entry = Descriptor::from(slot.read_volatile());
            Self { slot, bits, entry }
        }
    }
}

#[inline(always)]
pub(crate) unsafe fn walk(root: *mut u64, address: u64, stop: u32) -> Walk {
    let mut table = root;
    for bits in LEVELS {
        // SAFETY: 根表由 ASID 登记保证有效，表描述符仅由内核建立且指向完整页表。
        let found = unsafe { Walk::read(table, address, bits) };
        if bits <= stop || !found.entry.is_table(bits) {
            return found;
        }
        table = arch::phys_to_virt_ptr(PhysAddr::from(found.entry.output()));
    }
    unreachable!()
}

/// 查找到指定层级的槽。祖先缺失或被叶映射占用时返回空。
#[inline(always)]
pub(crate) unsafe fn walk_to_level(root: *mut u64, address: u64, stop: u32) -> Option<Walk> {
    let mut table = root;
    for bits in LEVELS {
        // SAFETY: 调用方保证根表有效，后续只沿有效的表描述符下探。
        let found = unsafe { Walk::read(table, address, bits) };
        if bits == stop {
            return Some(found);
        }
        if !found.entry.is_table(bits) {
            return None;
        }
        table = arch::phys_to_virt_ptr(PhysAddr::from(found.entry.output()));
    }
    None
}

/// 查找记录层级上的父项，只有它仍指向同一张页表时才返回槽。
#[inline(always)]
pub(crate) unsafe fn find_table_slot(
    root: *mut u64,
    address: u64,
    parent_bits: u32,
    physical: PhysAddr,
) -> *mut u64 {
    let [pgd, pud, ..] = LEVELS;
    let mut table = root;
    // SAFETY: 调用方保活根表，记录的父项位于 PGD、PUD 或 PMD。
    unsafe {
        for bits in [pgd, pud] {
            if bits == parent_bits {
                break;
            }
            let found = Walk::read(table, address, bits);
            if !found.entry.is_table(bits) {
                return ptr::null_mut();
            }
            table = arch::phys_to_virt_ptr(PhysAddr::from(found.entry.output()));
        }
        let found = Walk::read(table, address, parent_bits);
        if found.entry == Descriptor::table(physical.value()) {
            found.slot
        } else {
            ptr::null_mut()
        }
    }
}

/// 断开已验证的叶描述符，再使本核对应虚拟地址的翻译失效。
#[inline(always)]
pub(crate) unsafe fn clear_leaf(slot: *mut u64, asid: u16, address: u64) {
    // SAFETY: 调用方已核对叶项，本核独占写入，地址按叶项粒度对齐。
    unsafe {
        ptr::write_volatile(slot, 0);
        arch::tlb_invalidate_asid_va(asid, address);
    }
}

pub(crate) unsafe fn install_entry(slot: *mut u64, descriptor: Descriptor) {
    // SAFETY: 此项为空，旧翻译的失效已完成；新描述符必须对页表遍历可见。
    unsafe {
        ptr::write_volatile(slot, descriptor.value());
    }
    arch::pte_sync();
}

impl KernelState {
    #[inline(always)]
    pub(crate) fn root_for_asid(&self, asid: u16) -> Result<*mut u64> {
        let root = self.vm.asids.lookup_root(asid);
        if root.is_null() { Err(failed_lookup(0)) } else { Ok(root) }
    }

    /// # Safety
    /// 调用方须验证非空区间位于已登记的叶映射内，并屏蔽本核异常。
    /// `SINGLE_LINE` 要求整个区间位于同一个数据缓存维护步长内。
    pub(crate) unsafe fn maintain_cache<C: KernelConfig, const SINGLE_LINE: bool>(
        &self,
        operation: FrameOp,
        entry: Descriptor,
        target_mmu: impl FnOnce() -> u64,
        start: u64,
        end: u64,
    ) -> Result<()> {
        if entry.device() || (operation == FrameOp::InvalidateData && !entry.user_writable()) {
            return Err(InvocationError::new(ErrorCode::IllegalOperation));
        }
        // SAFETY: 调用方已验证根表和整段映射，并保持本核异常屏蔽。
        unsafe {
            if !arch::cache_uses_va::<C>(operation) {
                arch::unify_instruction::<C, SINGLE_LINE>(start, end);
                return Ok(());
            }
            let active_mmu = self.context.active_mmu;
            let target_mmu = target_mmu();
            let switch = target_mmu != active_mmu;
            if switch {
                arch::switch_mmu(target_mmu);
            }
            match operation {
                FrameOp::CleanData => arch::clean_data::<C, SINGLE_LINE>(start, end),
                FrameOp::InvalidateData => arch::invalidate_data::<C, SINGLE_LINE>(start, end),
                FrameOp::CleanInvalidateData => {
                    arch::clean_invalidate_data::<C, SINGLE_LINE>(start, end);
                },
                FrameOp::UnifyInstruction => arch::unify_instruction::<C, SINGLE_LINE>(start, end),
                _ => unreachable!(),
            }
            if switch {
                arch::switch_mmu(active_mmu);
            }
        }
        Ok(())
    }
}
