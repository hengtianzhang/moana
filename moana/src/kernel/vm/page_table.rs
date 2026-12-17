// SPDX-License-Identifier: Apache-2.0
//! 页表遍历、描述符更新和能力映射记录。

use core::ptr;

use moa_boot::{PAGE_SIZE, PGD_SIZE, PMD_SIZE, PT_ENTRIES, PUD_SIZE};
use moa_types::newtype;
use moa_uapi::PhysAddr;

use crate::arch::{self, Descriptor};
use crate::config::KernelConfig;

const LEVELS: [u32; 4] = [PGD_SIZE.ilog2(), PUD_SIZE.ilog2(), PMD_SIZE.ilog2(), PAGE_SIZE.ilog2()];

newtype! {
    /// Frame 和 `PageTable` 能力的映射记录。ASID 为零表示未映射。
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
pub(crate) unsafe fn walk<C: KernelConfig>(root: *mut u64, address: u64, stop: u32) -> Walk {
    let mut table = root;
    for bits in LEVELS {
        // SAFETY: 根表由 ASID 登记保证有效，表描述符仅由内核建立且指向完整页表。
        let found = unsafe { Walk::read(table, address, bits) };
        if bits <= stop || !found.entry.is_table(bits) {
            return found;
        }
        table = arch::phys_to_virt_ptr::<C, _>(PhysAddr::from(found.entry.output()));
    }
    unreachable!()
}

/// 查找到指定层级的槽。祖先缺失或被叶映射占用时返回空。
#[inline(always)]
pub(crate) unsafe fn walk_to_level<C: KernelConfig>(
    root: *mut u64,
    address: u64,
    stop: u32,
) -> Option<Walk> {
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
        table = arch::phys_to_virt_ptr::<C, _>(PhysAddr::from(found.entry.output()));
    }
    None
}

/// 查找记录层级上的父项，只有它仍指向同一张页表时才返回槽。
#[inline(always)]
pub(crate) unsafe fn find_table_slot<C: KernelConfig>(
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
            table = arch::phys_to_virt_ptr::<C, _>(PhysAddr::from(found.entry.output()));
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
        arch::tlb_invalidate_leaf(asid, address);
    }
}

pub(crate) unsafe fn install_entry(slot: *mut u64, descriptor: Descriptor) {
    // SAFETY: 此项为空，旧翻译的失效已完成。新翻译由返回 EL0 同步后使用。
    unsafe {
        ptr::write_volatile(slot, descriptor.value());
    }
    arch::pte_sync();
}
