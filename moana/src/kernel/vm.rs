// SPDX-License-Identifier: Apache-2.0
//! 每核地址空间状态、页表遍历和映射维护。

use core::ptr;

use moa_types::newtype;
use moa_uapi::{ErrorCode, FrameOp, LookupError, PhysAddr};

use super::KernelState;
use crate::arch::{self, Descriptor};
use crate::config::KernelConfig;
use crate::object::AsidTable;
use crate::syscall::InvocationError;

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

// VmState 自身按 8 字节对齐，登记表的 16 字节对齐取决于它在 KernelState 中的位置。
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
const _: () = {
    use core::mem::offset_of;

    use moa_sizes::Sizes;

    assert!(moa_align::is_aligned(offset_of!(KernelState, vm.asids), usize::SZ_16));
};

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
    pub(crate) const fn leaf(&self) -> bool {
        self.entry.valid() && !self.entry.is_table(self.bits)
    }

    /// 先断开旧描述符，再完成本核相应范围的 TLB 失效。
    pub(crate) unsafe fn clear(&self, asid: u16, address: u64) {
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
    pub(crate) fn root_for_asid(&self, identifier: u16) -> Result<*mut u64, InvocationError> {
        let root = self.vm.asids.root(identifier);
        if root.is_null() { Err(failed_lookup(0)) } else { Ok(root) }
    }

    pub(crate) unsafe fn maintain_cache<C: KernelConfig>(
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
}
