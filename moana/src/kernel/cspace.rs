// SPDX-License-Identifier: Apache-2.0
//! 能力槽布局和 `CSpace` 查找。

use core::mem::{align_of, offset_of, size_of};
use core::ptr::{self, NonNull};

use moa_sizes::Sizes;
use moa_uapi::{CapData, LookupError};

use super::{CapabilityKind, RawCap};
use crate::arch;
use crate::syscall::InvocationError;

/// 能力派生链节点。后继槽指针的低两位存放派生标志。
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct MdbNode {
    previous: *mut CapabilitySlot,
    next_flags: usize,
}

impl MdbNode {
    const FIRST_BADGED: usize = 1 << 0;
    const REVOCABLE: usize = 1 << 1;
    const FLAGS_MASK: usize = Self::FIRST_BADGED | Self::REVOCABLE;

    const fn initial_flags(revocable: bool) -> usize {
        if revocable { Self::FLAGS_MASK } else { 0 }
    }

    const fn unlinked(revocable: bool) -> Self {
        Self { previous: ptr::null_mut(), next_flags: Self::initial_flags(revocable) }
    }

    #[inline(always)]
    pub(crate) fn new(
        previous: *mut CapabilitySlot,
        next: *mut CapabilitySlot,
        revocable: bool,
    ) -> Self {
        Self { previous, next_flags: next as usize | Self::initial_flags(revocable) }
    }

    #[inline(always)]
    pub(crate) const fn prev(&self) -> *mut CapabilitySlot {
        self.previous
    }

    #[inline(always)]
    pub(crate) const fn set_prev(&mut self, previous: *mut CapabilitySlot) {
        self.previous = previous;
    }

    #[inline(always)]
    pub(crate) const fn next(&self) -> *mut CapabilitySlot {
        (self.next_flags & !Self::FLAGS_MASK) as *mut CapabilitySlot
    }

    #[inline(always)]
    pub(crate) fn set_next(&mut self, next: *mut CapabilitySlot) {
        self.next_flags = next as usize | (self.next_flags & Self::FLAGS_MASK);
    }

    #[inline(always)]
    pub(crate) const fn is_first_badged(&self) -> bool {
        self.next_flags & Self::FIRST_BADGED != 0
    }

    #[inline(always)]
    pub(crate) const fn is_revocable(&self) -> bool {
        self.next_flags & Self::REVOCABLE != 0
    }

    #[inline(always)]
    pub(crate) const fn inherit_first_badged(&mut self, removed: &Self) {
        self.next_flags |= removed.next_flags & Self::FIRST_BADGED;
    }
}

/// 能力槽，能力与派生关系各占两个机器字。
///
/// 槽地址在移动能力时保持不变。槽内存由所属内核对象持有。
/// 空槽仅以能力头部为零来表示，此时能力数据和派生链接均无效。
#[repr(C)]
#[derive(Debug)]
pub(crate) struct CapabilitySlot {
    pub(crate) cap: RawCap,
    pub(crate) mdb: MdbNode,
}

impl CapabilitySlot {
    /// 构造没有派生关系的槽；非空能力用于初始能力授予。
    pub(crate) const fn new(cap: RawCap) -> Self {
        Self { cap, mdb: MdbNode::unlinked(!cap.is_empty()) }
    }
}

/// 预解码根节点。每个地址仍须通过 guard 校验才能取得其槽。
#[inline(always)]
pub(crate) unsafe fn root_lookup(
    root: &RawCap,
) -> impl Fn(u64) -> Option<NonNull<CapabilitySlot>> + use<> {
    let radix = root.cnode_radix();
    let data = CapData::from(root.data());
    let full = root.is_kind(CapabilityKind::CNode) && radix + data.guard_size() == 64;
    let guard = data.guard();
    let base = root.pointer::<CapabilitySlot>();
    move |address| {
        if !full || address >> radix != guard {
            return None;
        }
        let index = address - (guard << radix);
        // SAFETY: 已确认根为存活的 CNode，槽表非空；去掉 guard 后的下标在表内。
        Some(unsafe { NonNull::new_unchecked(base.add(arch::word_to_usize(index))) })
    }
}

#[inline(always)]
unsafe fn root_slots<const N: usize>(
    root: &RawCap,
    addresses: &[u64; N],
) -> Option<[*mut CapabilitySlot; N]> {
    // SAFETY: 调用者保活本次查找经过的所有节点。
    let lookup = unsafe { root_lookup(root) };
    let mut slots = [ptr::null_mut(); N];
    for (slot, &address) in slots.iter_mut().zip(addresses) {
        *slot = lookup(address)?.as_ptr();
    }
    Some(slots)
}

/// 从同一 `CSpace` 解析端点和回复能力。一级 `CNode` 共用 radix、guard 和槽表基址。
#[inline(always)]
pub(crate) unsafe fn lookup_ipc_pair(
    root: &RawCap,
    endpoint: u64,
    reply: u64,
) -> Option<(&RawCap, &RawCap)> {
    // SAFETY: 调用者保活本核的 CSpace，返回的共享引用存续期间，已解析的能力槽须保持有效且不被改写。
    unsafe {
        let [endpoint_slot, reply_slot] = if let Some(slots) = root_slots(root, &[endpoint, reply])
        {
            slots
        } else {
            [lookup_nested(root, endpoint), lookup_nested(root, reply)]
        };
        Some((&endpoint_slot.as_ref()?.cap, &reply_slot.as_ref()?.cap))
    }
}

/// 同一 `CSpace` 中的快速查找共用根节点解码，失败时返回空指针并交给慢路径。
///
/// # Safety
///
/// 查找期间，调用方须保活根节点和可达的能力槽，并保持节点布局不变。
#[inline(always)]
pub(crate) unsafe fn slot_lookup(root: &RawCap) -> impl Fn(u64) -> *mut CapabilitySlot {
    // SAFETY: 调用方保证根节点和后备槽有效。
    let lookup = unsafe { root_lookup(root) };
    move |address| {
        // SAFETY: 非一级地址按相同的有效性约束逐层解析。
        lookup(address).map_or_else(|| unsafe { lookup_nested(root, address) }, NonNull::as_ptr)
    }
}

#[inline(never)]
unsafe fn lookup_nested(root: &RawCap, address: u64) -> *mut CapabilitySlot {
    // SAFETY: 调用方保活所有可达节点，成功时返回已验证的槽。
    unsafe { walk_cspace(root, address, 64, false).unwrap_or(ptr::null_mut()) }
}

/// 慢路径的 `CSpace` 寻址，支持 `CNode` 方法要求的精确深度。
///
/// # Errors
///
/// 返回完整的 guard、深度和缺失根节点错误。
///
/// # Safety
///
/// root 及其可达 `CNode` 必须满足 [`RawCap::new_cnode`] 的槽表有效性要求。
#[inline(always)]
pub(crate) unsafe fn lookup_slot(
    root: &RawCap,
    address: u64,
    depth: u64,
    exact: bool,
    source: bool,
) -> Result<*mut CapabilitySlot, InvocationError> {
    if !(1..=64).contains(&depth) {
        return Err(InvocationError::range(1, 64));
    }
    // SAFETY: 根和可达槽由调用方保活，深度已经校验。
    let result = unsafe {
        if depth == 64 {
            lookup_address(root, address, exact)
        } else {
            walk_cspace(root, address, depth, exact)
        }
    };
    result.map_err(|reason| InvocationError::Lookup { source, reason })
}

/// 解析完整的能力地址。根及其可达槽须在查找期间保持有效。
pub(crate) unsafe fn lookup_address(
    root: &RawCap,
    address: u64,
    exact: bool,
) -> Result<*mut CapabilitySlot, LookupError> {
    // SAFETY: 一级查找和嵌套查找使用同一个有效根。
    unsafe {
        if let Some(slot) = root_lookup(root)(address) {
            return Ok(slot.as_ptr());
        }
        walk_cspace(root, address, 64, exact)
    }
}

#[inline(never)]
unsafe fn walk_cspace(
    mut root: &RawCap,
    address: u64,
    depth: u64,
    exact: bool,
) -> Result<*mut CapabilitySlot, LookupError> {
    if !root.is_kind(CapabilityKind::CNode) {
        return Err(LookupError::InvalidRoot);
    }
    let mut remaining = depth;
    loop {
        let data = CapData::from(root.data());
        let guard_bits = data.guard_size();
        let radix = root.cnode_radix();
        if guard_bits > remaining
            || (guard_bits != 0
                && (address >> (remaining - guard_bits)) & mask(guard_bits) != data.guard())
        {
            return Err(LookupError::GuardMismatch {
                bits_left: remaining.truncate(),
                guard_bits: guard_bits.truncate(),
                guard: data.guard(),
            });
        }
        if radix == 0 || guard_bits + radix > remaining {
            return Err(LookupError::DepthMismatch {
                bits_left: remaining.truncate(),
                required_bits: (guard_bits + radix).truncate(),
            });
        }
        remaining -= guard_bits + radix;
        let index = arch::word_to_usize((address >> remaining) & mask(radix));
        // SAFETY: radix 限制槽下标，CNode 存储的有效性由调用方保证。
        let slot = unsafe { root.pointer::<CapabilitySlot>().add(index) };
        if remaining == 0 {
            return Ok(slot);
        }
        // SAFETY: slot 指向上一行已经检查范围的有效能力槽。
        root = unsafe { &(*slot).cap };
        if !root.is_kind(CapabilityKind::CNode) {
            if exact {
                return Err(LookupError::DepthMismatch {
                    bits_left: remaining.truncate(),
                    required_bits: 0,
                });
            }
            return Ok(slot);
        }
    }
}

const fn mask(bits: u64) -> u64 {
    u64::MAX >> (64 - bits)
}

const _: () = {
    assert!(size_of::<MdbNode>() == usize::SZ_16);
    assert!(offset_of!(MdbNode, previous) == 0);
    assert!(offset_of!(MdbNode, next_flags) == usize::SZ_8);
    assert!(size_of::<CapabilitySlot>() == usize::SZ_32);
    assert!(align_of::<CapabilitySlot>() == usize::SZ_8);
    assert!(offset_of!(CapabilitySlot, cap) == 0);
    assert!(offset_of!(CapabilitySlot, mdb) == usize::SZ_16);
};
