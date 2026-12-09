// SPDX-License-Identifier: Apache-2.0
//! 每核地址空间状态、页表遍历和映射维护。

use core::ptr;

use moa_boot::{PAGE_SIZE, PGD_SIZE, PMD_SIZE, PT_ENTRIES, PUD_SIZE};
use moa_types::newtype;
use moa_uapi::{ErrorCode, FrameOp, LookupError, PhysAddr};

use super::KernelState;
use crate::arch::{self, Descriptor};
use crate::config::KernelConfig;
use crate::object::AsidTable;
use crate::syscall::{InvocationError, Result};

const TABLE_LEVELS: [u32; 3] = [PGD_SIZE.ilog2(), PUD_SIZE.ilog2(), PMD_SIZE.ilog2()];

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
    /// Frame、PageTable 和 VSpace 能力的映射记录。ASID 为零表示未映射。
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

    pub(crate) const fn leaf(&self) -> bool {
        self.entry.valid() && !self.entry.is_table(self.bits)
    }

    /// 先断开旧描述符，再完成本核相应范围的 TLB 失效。
    pub(crate) unsafe fn clear(&self, asid: u16, address: u64) {
        // SAFETY: 调用方已确认此项仍属于待撤销映射，本核独占页表写入。
        unsafe {
            ptr::write_volatile(self.slot, 0);
            if self.leaf() {
                arch::tlb_invalidate_asid_va(asid, address);
            } else {
                arch::tlb_invalidate_asid(asid);
            }
        }
    }
}

pub(crate) const fn invalid_cap(index: u64) -> InvocationError {
    InvocationError::argument(ErrorCode::InvalidCapability, index)
}

pub(crate) fn failed_lookup(bits: u32) -> InvocationError {
    let bits_left = bits.truncate();
    InvocationError::Lookup { source: false, reason: LookupError::MissingCapability { bits_left } }
}

#[inline(always)]
pub(crate) unsafe fn walk(root: *mut u64, address: u64, stop: u32) -> Walk {
    let mut table = root;
    let [pgd, pud, pmd] = TABLE_LEVELS;
    for bits in [pgd, pud, pmd, PAGE_SIZE.ilog2()] {
        // SAFETY: 根表由 ASID 登记保证有效，表描述符仅由内核建立且指向完整页表。
        let found = unsafe { Walk::read(table, address, bits) };
        if bits <= stop || !found.entry.is_table(bits) {
            return found;
        }
        table = arch::phys_to_virt_ptr(PhysAddr::from(found.entry.output()));
    }
    unreachable!()
}

/// 沿地址路径查找指向指定页表的槽。
#[inline(always)]
pub(crate) unsafe fn find_table_slot(root: *mut u64, address: u64, physical: PhysAddr) -> *mut u64 {
    // 用户页表的非叶描述符由 Descriptor::table 构造。
    let target = Descriptor::table(physical.value());
    let mut table = root;
    for bits in TABLE_LEVELS {
        // SAFETY: 调用方保证根表有效，后续只沿有效的表描述符下探。
        let found = unsafe { Walk::read(table, address, bits) };
        if found.entry == target {
            return found.slot;
        }
        if !found.entry.is_table(bits) {
            break;
        }
        table = arch::phys_to_virt_ptr(PhysAddr::from(found.entry.output()));
    }
    ptr::null_mut()
}

pub(crate) unsafe fn install_entry(slot: *mut u64, descriptor: Descriptor) {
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
    #[inline(always)]
    pub(crate) fn root_for_asid(&self, asid: u16) -> Result<*mut u64> {
        let root = self.vm.asids.lookup_root(asid);
        if root.is_null() { Err(failed_lookup(0)) } else { Ok(root) }
    }

    pub(crate) unsafe fn maintain_cache<C: KernelConfig>(
        &self,
        operation: FrameOp,
        entry: Descriptor,
        root: *mut u64,
        asid: u16,
        start: u64,
        end: u64,
    ) -> Result<()> {
        if entry.device() || (operation == FrameOp::InvalidateData && !entry.user_writable()) {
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
}
