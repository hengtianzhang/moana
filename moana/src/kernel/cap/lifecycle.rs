// SPDX-License-Identifier: Apache-2.0
//! 能力派生、MDB 链接和槽的渐进删除。

use core::ptr;

use moa_uapi::{CapData, CapRights, ErrorCode};

use super::{CapabilityKind, CapabilitySlot, MdbNode, RawCap};
use crate::arch;
use crate::config::KernelConfig;
use crate::kernel::{KernelState, Mapping, WaitQueue};
use crate::object::{
    AsidPoolCap, CNodeCap, DebugContextCap, Endpoint, EndpointCap, FpContextCap, FrameCap,
    IpiSignalCap, IrqHandlerCap, Notification, NotificationCap, PageTableCap, PageTableMapping,
    PmuContextCap, ReplyCap, RetypeProgress, SchedContextCap, Tcb, UntypedCap, VSpaceCap,
};
use crate::syscall::{InvocationError, Result};

impl KernelState {
    pub(crate) unsafe fn derive_cap(slot: *mut CapabilitySlot, cap: &RawCap) -> Result<RawCap> {
        // SAFETY: slot 及其 MDB 链接由本核维护，cap 是 slot 的能力或其减权结果。
        unsafe {
            let illegal = InvocationError::new(ErrorCode::IllegalOperation);
            match cap.kind() {
                None
                | Some(
                    CapabilityKind::IrqControl
                    | CapabilityKind::Zombie
                    | CapabilityKind::RetypeReservation
                    | CapabilityKind::IpcCleanup,
                ) => Err(illegal),
                Some(CapabilityKind::IrqHandler)
                    if !IrqHandlerCap::unchecked_from(cap).is_configured() =>
                {
                    Err(illegal)
                },
                Some(CapabilityKind::IpiSignal)
                    if !IpiSignalCap::unchecked_from(cap).is_configured() =>
                {
                    Err(illegal)
                },
                Some(CapabilityKind::AsidPool)
                    if !AsidPoolCap::unchecked_from(cap).is_registered() =>
                {
                    Err(illegal)
                },
                Some(CapabilityKind::Untyped) if !Self::first_child(slot).is_null() => {
                    Err(InvocationError::new(ErrorCode::RevokeFirst))
                },
                Some(CapabilityKind::PageTable)
                    if PageTableCap::unchecked_from(cap).mapping() == PageTableMapping::NONE =>
                {
                    Err(illegal)
                },
                Some(CapabilityKind::VSpace) if VSpaceCap::unchecked_from(cap).asid() == 0 => {
                    Err(illegal)
                },
                Some(CapabilityKind::Frame) => {
                    Ok(FrameCap::unchecked_from(cap).with_mapping(Mapping::NONE))
                },
                _ => Ok(*cap),
            }
        }
    }

    pub(crate) unsafe fn insert_cap(
        source: *mut CapabilitySlot,
        dest: *mut CapabilitySlot,
        cap: RawCap,
    ) {
        // SAFETY: dest 是有效空槽且不同于 source，MDB 链由本核独占。
        unsafe {
            let old = &(*source).cap;
            let untyped = old.is_kind(CapabilityKind::Untyped);
            let revocable = untyped
                || (matches!(
                    old.kind(),
                    Some(CapabilityKind::Endpoint | CapabilityKind::Notification)
                ) && old.data() != cap.data());
            if untyped
                && cap.is_kind(CapabilityKind::Untyped)
                && old.physical_address().value() == cap.physical_address().value()
            {
                let old = UntypedCap::unchecked_from(old);
                let length = old.bounds().1;
                if length == UntypedCap::unchecked_from(&cap).bounds().1 {
                    (*source).cap = old.with_cursor(length);
                }
            }
            let next = (*source).mdb.replace_next(dest);
            (*dest).cap = cap;
            (*dest).mdb = MdbNode::new(source, next, revocable);
            if !next.is_null() {
                (*next).mdb.set_prev(dest);
            }
        }
    }

    pub(crate) unsafe fn move_cap(
        source: *mut CapabilitySlot,
        dest: *mut CapabilitySlot,
        cap: RawCap,
    ) {
        // SAFETY: 两个槽有效且不同，dest 为空，source 持有能力及有效 MDB 链接。
        unsafe {
            (*dest).cap = cap;
            (*dest).mdb = (*source).mdb;
            RetypeProgress::update_slot(&cap, dest);
            let previous = (*dest).mdb.prev();
            if !previous.is_null() {
                (*previous).mdb.set_next(dest);
            }
            let next = (*dest).mdb.next();
            if !next.is_null() {
                (*next).mdb.set_prev(dest);
            }
            (*source).cap.clear();
        }
    }

    pub(crate) unsafe fn swap_caps(a: *mut CapabilitySlot, b: *mut CapabilitySlot) {
        // SAFETY: 两槽均持有能力及有效 MDB 链接，交换后逐项修正地址引用。
        unsafe {
            if a == b {
                return;
            }
            ptr::swap(a, b);
            for slot in [a, b] {
                RetypeProgress::update_slot(&(*slot).cap, slot);
                let mdb = &mut (*slot).mdb;
                let previous = mdb.prev();
                if previous == a {
                    mdb.set_prev(b);
                } else if previous == b {
                    mdb.set_prev(a);
                }
                let next = mdb.next();
                if next == a {
                    mdb.set_next(b);
                } else if next == b {
                    mdb.set_next(a);
                }
            }
            for slot in [a, b] {
                let previous = (*slot).mdb.prev();
                if !previous.is_null() {
                    (*previous).mdb.set_next(slot);
                }
                let next = (*slot).mdb.next();
                if !next.is_null() {
                    (*next).mdb.set_prev(slot);
                }
            }
        }
    }

    #[inline(always)]
    pub(crate) unsafe fn first_child(slot: *mut CapabilitySlot) -> *mut CapabilitySlot {
        // SAFETY: slot 持有能力，其 MDB 后继槽有效或为空指针。
        unsafe {
            let mdb = &(*slot).mdb;
            let next = mdb.next();
            if !next.is_null() && mdb.is_revocable() && Self::is_parent(slot, next) {
                next
            } else {
                ptr::null_mut()
            }
        }
    }

    #[inline(always)]
    pub(crate) unsafe fn has_untyped_children(
        slot: *mut CapabilitySlot,
        start: u64,
        bytes: u64,
    ) -> bool {
        // SAFETY: slot 持有该区间的 Untyped，其 MDB 后继有效或为空。
        unsafe {
            let mdb = &(*slot).mdb;
            let next = mdb.next();
            !next.is_null()
                && mdb.is_revocable()
                && Self::untyped_contains(&(*next).cap, start, bytes)
        }
    }

    unsafe fn is_parent(parent: *mut CapabilitySlot, child: *mut CapabilitySlot) -> bool {
        // SAFETY: 两个槽和它们的能力均有效。
        unsafe {
            let a = &(*parent).cap;
            let b = &(*child).cap;
            if a.is_kind(CapabilityKind::Untyped) {
                let (start, bytes) = UntypedCap::unchecked_from(a).bounds();
                return Self::untyped_contains(b, start, bytes);
            }
            if !a.same_object(b) {
                return false;
            }
            match a.kind() {
                Some(CapabilityKind::Endpoint | CapabilityKind::Notification) => {
                    a.data() == 0 || (a.data() == b.data() && !(*child).mdb.is_first_badged())
                },
                _ => true,
            }
        }
    }

    pub(crate) unsafe fn final_cap(slot: *mut CapabilitySlot) -> bool {
        // SAFETY: 能力副本在 MDB 中保持相邻，前后链接均有效。
        unsafe {
            let cap = &(*slot).cap;
            for neighbour in [(*slot).mdb.prev(), (*slot).mdb.next()] {
                if !neighbour.is_null() && (*neighbour).cap.same_object(cap) {
                    return false;
                }
            }
            true
        }
    }

    pub(crate) unsafe fn empty_slot(slot: *mut CapabilitySlot) {
        // SAFETY: 对象清理已经完成，只移除有效 MDB 节点。
        unsafe {
            let previous = (*slot).mdb.prev();
            let next = (*slot).mdb.next();
            if !previous.is_null() {
                (*previous).mdb.set_next(next);
            }
            if !next.is_null() {
                (*next).mdb.set_prev(previous);
                (*next).mdb.inherit_first_badged(&(*slot).mdb);
            }
            RetypeProgress::update_slot(&(*slot).cap, ptr::null_mut());
            (*slot).cap.clear();
        }
    }

    #[inline(always)]
    fn untyped_contains(cap: &RawCap, start: u64, bytes: u64) -> bool {
        Self::object_physical_address(cap)
            .is_some_and(|address| address >= start && address - start < bytes)
    }

    const fn object_physical_address(cap: &RawCap) -> Option<u64> {
        match cap.kind() {
            None
            | Some(
                CapabilityKind::SchedControl
                | CapabilityKind::DomainControl
                | CapabilityKind::IrqControl
                | CapabilityKind::AsidControl
                | CapabilityKind::PowerControl
                | CapabilityKind::PmuControl,
            ) => None,
            Some(_) => Some(cap.physical_address().value()),
        }
    }
}

pub(crate) const fn update_data(cap: &RawCap, data: u64, preserve: bool) -> Result<RawCap> {
    let value = match cap.kind() {
        Some(CapabilityKind::Endpoint | CapabilityKind::Notification) => {
            if preserve || cap.data() != 0 {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            data
        },
        Some(CapabilityKind::CNode) => {
            // SAFETY: 已匹配 CNode 类型。
            return unsafe { CNodeCap::unchecked_from(cap) }.with_guard(CapData::from(data));
        },
        _ => cap.data(),
    };
    // SAFETY: 已根据能力种类验证新数据，不改变对象地址或权限。
    Ok(unsafe { cap.with_data(value) })
}

pub(crate) fn mask_rights(cap: &RawCap, rights: CapRights) -> RawCap {
    let mask = match cap.kind() {
        Some(CapabilityKind::Endpoint | CapabilityKind::PowerControl) => CapRights::ALL,
        Some(CapabilityKind::Notification | CapabilityKind::Frame | CapabilityKind::PmuContext) => {
            CapRights::READ | CapRights::WRITE
        },
        Some(CapabilityKind::PmuControl) => CapRights::WRITE,
        Some(CapabilityKind::Reply) => CapRights::GRANT,
        _ => return *cap,
    };
    cap.with_masked_rights(CapRights::from(rights.value() | !mask.value()))
}

impl KernelState {
    pub(crate) unsafe fn delete_slot<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        slot: *mut CapabilitySlot,
    ) -> Result<()> {
        // SAFETY: slot 与 MDB 有效，渐进清理把剩余工作保存在 zombie 能力中。
        unsafe { self.delete_slot_inner::<C>(current, slot, true) }
    }

    unsafe fn delete_slot_inner<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        slot: *mut CapabilitySlot,
        immediate: bool,
    ) -> Result<()> {
        // SAFETY: 每次降阶后保持 MDB 与 zombie 引用有效；非立即模式不会向下递归。
        unsafe {
            loop {
                let mut cap = (*slot).cap;
                if cap.is_empty() {
                    return Ok(());
                }
                if !cap.is_kind(CapabilityKind::Zombie) && !cap.is_kind(CapabilityKind::IpcCleanup)
                {
                    cap = self.finalise_cap::<C>(current, slot, &cap)?;
                    if cap.is_empty() {
                        Self::empty_slot(slot);
                        return Ok(());
                    }
                    (*slot).cap = cap;
                }
                if cap.is_kind(CapabilityKind::IpcCleanup) {
                    self.cancel_waiters::<C>(current, cap.pointer::<C, WaitQueue>())?;
                    Self::empty_slot(slot);
                    return Ok(());
                }
                // 递归删除可能改写同一槽，返回后须与旧能力比较。
                let zombie = cap;
                let base = zombie.pointer::<C, CapabilitySlot>();
                let count = zombie.data();
                if count == 0 || (count == 1 && base == slot) {
                    Self::empty_slot(slot);
                    return Ok(());
                }
                if immediate {
                    let last = base.add(arch::word_to_usize(count) - 1);
                    self.delete_slot_inner::<C>(current, last, false)?;
                    if (*slot).cap == zombie {
                        (*slot).cap = zombie.with_data(count - 1);
                    }
                } else {
                    if base == slot {
                        return Ok(());
                    }
                    if (*base).cap.is_empty() {
                        Self::move_cap(slot, base, zombie);
                    } else {
                        Self::swap_caps(base, slot);
                    }
                }
                self.preemption_point::<C>(current)?;
            }
        }
    }

    unsafe fn finalise_cap<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        slot: *mut CapabilitySlot,
        cap: &RawCap,
    ) -> Result<RawCap> {
        // SAFETY: slot 的能力有效，仅最后一份能力销毁对象和它持有的链接。
        unsafe {
            let kind = cap.kind();
            if matches!(
                kind,
                Some(
                    CapabilityKind::Endpoint
                        | CapabilityKind::Notification
                        | CapabilityKind::Reply
                        | CapabilityKind::SchedContext
                        | CapabilityKind::FpContext
                        | CapabilityKind::DebugContext
                        | CapabilityKind::PmuContext
                        | CapabilityKind::Tcb
                        | CapabilityKind::CNode
                )
            ) && !Self::final_cap(slot)
            {
                return Ok(RawCap::EMPTY);
            }

            match kind {
                Some(CapabilityKind::Endpoint) => {
                    let endpoint = EndpointCap::unchecked_from(cap).endpoint::<C>();
                    return Ok(Self::ipc_cleanup(cap, Endpoint::wait_queue(endpoint)));
                },
                Some(CapabilityKind::Notification) => {
                    let notification = NotificationCap::unchecked_from(cap).notification::<C>();
                    Self::detach_notification(notification);
                    return Ok(Self::ipc_cleanup(cap, Notification::wait_queue(notification)));
                },
                Some(CapabilityKind::Reply) => {
                    self.cancel_reply(ReplyCap::unchecked_from(cap).reply::<C>(), true);
                },
                Some(CapabilityKind::SchedContext) => {
                    self.forget_sc::<C>(SchedContextCap::unchecked_from(cap).context::<C>());
                },
                Some(CapabilityKind::FpContext) => {
                    self.detach_fp_context(
                        current,
                        FpContextCap::unchecked_from(cap).context::<C>(),
                    );
                },
                Some(CapabilityKind::DebugContext) => {
                    self.detach_debug(current, DebugContextCap::unchecked_from(cap).context::<C>());
                },
                Some(CapabilityKind::PmuContext) => {
                    self.detach_pmu(PmuContextCap::unchecked_from(cap).context::<C>());
                },
                Some(CapabilityKind::Tcb) => {
                    return Ok(self.finalise_tcb::<C>(current, cap));
                },
                Some(CapabilityKind::CNode) => {
                    return Ok(RawCap::new_with_phys_data(
                        CapabilityKind::Zombie,
                        cap.physical_address(),
                        1 << CNodeCap::unchecked_from(cap).radix(),
                    ));
                },
                Some(CapabilityKind::Frame) => {
                    self.unmap_frame::<C>(FrameCap::unchecked_from(cap));
                },
                Some(CapabilityKind::PageTable) => {
                    let table = PageTableCap::unchecked_from(cap);
                    let mapping = table.mapping();
                    if mapping != PageTableMapping::NONE && Self::final_cap(slot) {
                        self.detach_page_table::<C>(cap.physical_address(), mapping);
                    }
                },
                Some(CapabilityKind::VSpace) => {
                    self.finalise_vspace::<C>(
                        current,
                        slot,
                        VSpaceCap::unchecked_from(cap),
                        Self::final_cap(slot),
                    );
                },
                Some(CapabilityKind::AsidPool) => {
                    let pool = AsidPoolCap::unchecked_from(cap);
                    if pool.is_registered() {
                        self.finalise_asid_pool::<C>(pool, Self::final_cap(slot));
                    }
                },
                Some(CapabilityKind::IrqHandler) => {
                    let handler = IrqHandlerCap::unchecked_from(cap);
                    if handler.is_configured() && Self::final_cap(slot) {
                        self.finalise_irq_handler::<C>(current, handler)?;
                    }
                },
                _ => {},
            }
            Ok(RawCap::EMPTY)
        }
    }

    unsafe fn ipc_cleanup(cap: &RawCap, queue: *mut WaitQueue) -> RawCap {
        // SAFETY: 队列位于对象起始处。内部能力继续通过 MDB 保活对象。
        unsafe {
            if (*queue).head.is_null() {
                RawCap::EMPTY
            } else {
                RawCap::new_with_phys_data(CapabilityKind::IpcCleanup, cap.physical_address(), 0)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    mod config {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/board.rs"));
    }

    use core::{array, ptr};

    use config::TestBoard;
    use moa_uapi::{CapRights, ErrorCode, PhysAddr};

    use super::{CapabilityKind, CapabilitySlot, RawCap, mask_rights, update_data};
    use crate::kernel::KernelState;
    use crate::object::Endpoint;

    #[test]
    fn power_derivations_intersect_rights_and_ignore_cap_data() {
        // SAFETY: 电源能力没有后备对象，构造参数与根任务的初始能力一致。
        let root = unsafe { RawCap::new_with_rights(CapabilityKind::PowerControl, CapRights::ALL) };
        for source in 0..=CapRights::ALL.value() {
            let cap = mask_rights(&root, CapRights::from(source));
            for request in 0..=CapRights::ALL.value() {
                let copy = mask_rights(&cap, CapRights::from(request));
                assert_eq!(copy.rights().value(), source & request);
                assert_eq!(update_data(&copy, u64::MAX, false).unwrap(), copy);
            }
        }
    }

    #[test]
    fn revoke_badged_parent_removes_copies_but_preserves_sibling_badge() {
        let mut kernel = KernelState::test_storage();
        let mut endpoint = Endpoint::new();
        let mut slots: [CapabilitySlot; 4] = array::from_fn(|_| CapabilitySlot::new(RawCap::EMPTY));
        // SAFETY: 独占对象和四个槽地址固定，派生过程维护 MDB。
        unsafe {
            let cap = RawCap::new_with_rights_phys(
                CapabilityKind::Endpoint,
                CapRights::ALL,
                PhysAddr::from(ptr::from_mut(&mut endpoint) as u64),
            );
            let base = slots.as_mut_ptr();
            base.write(CapabilitySlot::new(cap));
            KernelState::insert_cap(base, base.add(3), cap.with_data(22));
            KernelState::insert_cap(base, base.add(1), cap.with_data(11));
            KernelState::insert_cap(base.add(1), base.add(2), cap.with_data(11));
            assert_eq!(KernelState::first_child(base.add(1)), base.add(2));
            kernel.delete_slot::<TestBoard>(ptr::null_mut(), base.add(2)).unwrap();
            assert!(KernelState::first_child(base.add(1)).is_null());
            assert!(!KernelState::first_child(base).is_null());
            assert_eq!((*base.add(3)).cap.data(), 22);
            assert_eq!(KernelState::derive_cap(base, &cap).unwrap(), cap);
            assert_eq!(
                KernelState::derive_cap(base, &RawCap::EMPTY).unwrap_err().code(),
                ErrorCode::IllegalOperation
            );
        }
    }

    #[test]
    fn moving_swapping_and_unlinking_preserve_mdb_flags() {
        let mut endpoint = Endpoint::new();
        // SAFETY: 端点和槽在派生链操作期间存活且地址稳定。
        unsafe {
            let cap = RawCap::new_with_rights_phys(
                CapabilityKind::Endpoint,
                CapRights::ALL,
                PhysAddr::from(ptr::from_mut(&mut endpoint) as u64),
            );
            let mut slots = array::from_fn(|_| CapabilitySlot::new(RawCap::EMPTY));
            let [root, parent, child, destination] = slots.each_mut().map(ptr::from_mut);
            root.write(CapabilitySlot::new(cap));

            let badge = cap.with_data(11);
            KernelState::insert_cap(root, parent, badge);
            KernelState::insert_cap(parent, child, badge);
            KernelState::move_cap(parent, destination, badge);
            assert!((*parent).cap.is_empty());
            assert_eq!((*root).mdb.next(), destination);
            assert_eq!((*destination).mdb.prev(), root);
            assert_eq!((*destination).mdb.next(), child);
            assert_eq!((*child).mdb.prev(), destination);

            KernelState::swap_caps(destination, child);
            assert_eq!((*root).mdb.next(), child);
            assert_eq!((*child).mdb.prev(), root);
            assert_eq!((*child).mdb.next(), destination);
            assert_eq!((*destination).mdb.prev(), child);
            assert!((*child).mdb.is_revocable());
            assert!((*child).mdb.is_first_badged());
            assert!(!(*destination).mdb.is_revocable());
            assert!(!(*destination).mdb.is_first_badged());

            KernelState::empty_slot(child);
            assert_eq!((*root).mdb.next(), destination);
            assert_eq!((*destination).mdb.prev(), root);
            assert!(!(*destination).mdb.is_revocable());
            assert!((*destination).mdb.is_first_badged());
        }
    }
}
