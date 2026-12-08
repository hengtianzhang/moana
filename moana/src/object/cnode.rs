// SPDX-License-Identifier: Apache-2.0
//! `CNode` 能力编码、guard 和固定槽操作。

use moa_uapi::{CAP_ADDRESS_BITS, CNodeOp, CapData, CapRights, ErrorCode, LookupError, PhysAddr};

use super::Endpoint;
use crate::config::KernelConfig;
use crate::kernel::{
    CapabilityKind, CapabilitySlot, KernelState, RawCap, mask_rights, resolve_slot_at_depth,
    update_data,
};
use crate::syscall::{Invocation, InvocationError};

impl RawCap {
    const CNODE_RADIX_MASK: u8 = 0x3f;

    /// # Safety
    /// 地址须指向存活的槽表，radix 须与表大小一致。
    /// `guard_size` 与 radix 之和须在能力地址位宽内。
    pub(crate) const unsafe fn new_cnode(
        physical: PhysAddr,
        guard: u64,
        rights: CapRights,
        radix: u8,
    ) -> Self {
        // SAFETY: 调用方保证槽表、位数及 guard 与权限有效。
        unsafe {
            Self::new(
                CapabilityKind::CNode,
                rights,
                radix & Self::CNODE_RADIX_MASK,
                physical,
                guard,
            )
        }
    }

    /// 读取 `CNode` 槽数的以 2 为底的对数。
    #[inline(always)]
    pub(crate) const fn cnode_radix(&self) -> u64 {
        (self.meta_private() & Self::CNODE_RADIX_MASK) as u64
    }
}

pub(crate) const fn cnode_guard(cap: &RawCap, data: u64) -> Result<u64, InvocationError> {
    let guard = CapData::from(data);
    if guard.guard_size() + cap.cnode_radix() > CAP_ADDRESS_BITS {
        return Err(InvocationError::new(ErrorCode::IllegalOperation));
    }
    let mask = if guard.guard_size() == 0 {
        0
    } else {
        u64::MAX >> (u64::BITS as u64 - guard.guard_size())
    };
    Ok(CapData::cnode(guard.guard() & mask, guard.guard_size()).value())
}

impl KernelState {
    pub(crate) unsafe fn invoke_cnode<C: KernelConfig>(
        &mut self,
        invocation: &Invocation,
    ) -> Result<(), InvocationError> {
        // SAFETY: 所有槽均经精确深度查找；固定槽操作在全部检查完成后提交。
        unsafe {
            let op = CNodeOp::try_from(invocation.label)
                .ok_or_else(|| InvocationError::new(ErrorCode::IllegalOperation))?;
            invocation.require(2, 0)?;
            let dest = resolve_slot_at_depth(
                &(*invocation.slot).cap,
                invocation.word(0),
                invocation.word(1),
                true,
                false,
            )?;
            match op {
                CNodeOp::Delete => return self.delete_slot::<C>(invocation.thread, dest),
                CNodeOp::Revoke => {
                    while !(*dest).cap.is_empty() && Self::has_children(dest) {
                        self.delete_slot::<C>(invocation.thread, (*dest).mdb.next())?;
                        self.preemption_point::<C>(invocation.thread)?;
                    }
                    return Ok(());
                },
                CNodeOp::CancelBadgedSends => {
                    let cap = &(*dest).cap;
                    if !cap.is_kind(CapabilityKind::Endpoint) || cap.rights() != CapRights::ALL {
                        return Err(InvocationError::new(ErrorCode::IllegalOperation));
                    }
                    let endpoint = cap.pointer::<Endpoint>();
                    return self.cancel_badged_sends::<C>(invocation.thread, endpoint, cap.data());
                },
                CNodeOp::Rotate => return Self::rotate_invocation(invocation, dest),
                _ => {},
            }
            let words = match op {
                CNodeOp::Copy | CNodeOp::Mutate => 5,
                CNodeOp::Mint => 6,
                _ => 4,
            };
            invocation.require(words, 1)?;
            if !(*dest).cap.is_empty() {
                return Err(InvocationError::new(ErrorCode::DeleteFirst));
            }
            let source = resolve_slot_at_depth(
                invocation.cap(0),
                invocation.word(2),
                invocation.word(3),
                true,
                true,
            )?;
            require_source(source)?;
            let mut cap = (*source).cap;
            if matches!(op, CNodeOp::Copy | CNodeOp::Mint) {
                cap = mask_rights(&cap, CapRights::from(invocation.word(4)));
                if op == CNodeOp::Mint {
                    cap = update_data(&cap, invocation.word(5), false)?;
                }
                cap = Self::derive_cap(source, &cap)?;
                Self::insert_cap(source, dest, cap);
            } else {
                if op == CNodeOp::Mutate {
                    cap = update_data(&cap, invocation.word(4), true)?;
                }
                Self::move_cap(source, dest, cap);
            }
            Ok(())
        }
    }

    unsafe fn rotate_invocation(
        invocation: &Invocation,
        dest: *mut CapabilitySlot,
    ) -> Result<(), InvocationError> {
        // SAFETY: dest 已验证，另外两个槽在更新数据和 MDB 之前完成查找及别名检查。
        unsafe {
            invocation.require(8, 2)?;
            let pivot = resolve_slot_at_depth(
                invocation.cap(0),
                invocation.word(3),
                invocation.word(4),
                true,
                true,
            )?;
            let source = resolve_slot_at_depth(
                invocation.cap(1),
                invocation.word(6),
                invocation.word(7),
                true,
                true,
            )?;
            require_source(pivot)?;
            require_source(source)?;
            if pivot == source || pivot == dest {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            if dest != source && !(*dest).cap.is_empty() {
                return Err(InvocationError::new(ErrorCode::DeleteFirst));
            }
            let pivot_cap = update_data(&(*pivot).cap, invocation.word(2), true)?;
            let source_cap = update_data(&(*source).cap, invocation.word(5), true)?;
            if source == dest {
                Self::swap_caps(pivot, source);
                (*dest).cap = pivot_cap;
                (*pivot).cap = source_cap;
            } else {
                Self::move_cap(pivot, dest, pivot_cap);
                Self::move_cap(source, pivot, source_cap);
            }
            Ok(())
        }
    }
}

unsafe fn require_source(slot: *mut CapabilitySlot) -> Result<(), InvocationError> {
    // SAFETY: 调用方已完成槽寻址，这里只读取能力类型。
    if unsafe { (*slot).cap.is_empty() } {
        Err(InvocationError::Lookup {
            source: true,
            reason: LookupError::MissingCapability { bits_left: 0 },
        })
    } else {
        Ok(())
    }
}
