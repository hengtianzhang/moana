// SPDX-License-Identifier: Apache-2.0
//! 能力派生链及 `CNode` 的固定槽操作。

use core::ptr;

use moa_uapi::{CNodeOp, CapData, CapRights, ErrorCode, LookupError};

use super::{
    Capability, CapabilityKind, CapabilitySlot, Endpoint, Mapping, Notification, Reply,
    SchedulingContext, Tcb, TcbSlot, ThreadState, capability,
};
use crate::arch;
use crate::config::KernelConfig;
use crate::kernel::{KernelState, WaitQueue};
use crate::syscall::{Invocation, InvocationError};

impl CapabilitySlot {
    pub(crate) const fn next(&self) -> *mut Self {
        (self.next_flags & !3) as *mut Self
    }

    pub(crate) fn set_next(&mut self, next: *mut Self) {
        self.next_flags = next as usize | (self.next_flags & 3);
    }
}

impl KernelState {
    pub(crate) unsafe fn derive_cap<const RAM_BASE: u64>(
        slot: *mut CapabilitySlot,
        cap: &Capability,
    ) -> Result<Capability, InvocationError> {
        // SAFETY: slot 及其 MDB 链接由本核维护，cap 是 slot 的能力或其减权结果。
        unsafe {
            match cap.kind() {
                CapabilityKind::Null
                | CapabilityKind::IrqControl
                | CapabilityKind::Zombie
                | CapabilityKind::UnconfiguredIrqHandler
                | CapabilityKind::UnconfiguredIpiSignal
                | CapabilityKind::UnconfiguredAsidPool => {
                    Err(InvocationError::new(ErrorCode::IllegalOperation))
                },
                CapabilityKind::Untyped | CapabilityKind::SharedUntyped
                    if Self::has_children::<RAM_BASE>(slot) =>
                {
                    Err(InvocationError::new(ErrorCode::RevokeFirst))
                },
                CapabilityKind::PageTable | CapabilityKind::VSpace if cap.mapping().asid() == 0 => {
                    Err(InvocationError::new(ErrorCode::IllegalOperation))
                },
                CapabilityKind::Frame => Ok(cap.with_mapping(Mapping::NONE)),
                _ => Ok(*cap),
            }
        }
    }

    pub(crate) unsafe fn insert_cap(
        source: *mut CapabilitySlot,
        dest: *mut CapabilitySlot,
        cap: Capability,
    ) {
        // SAFETY: dest 是有效空槽且不同于 source，MDB 链由本核独占。
        unsafe {
            let old = &(*source).cap;
            let revocable = old.is_untyped()
                || (old.kind() == CapabilityKind::Frame
                    && cap.kind() == CapabilityKind::DebugPatch)
                || (matches!(old.kind(), CapabilityKind::Endpoint | CapabilityKind::Notification)
                    && old.data() != cap.data());
            let exhaust = old.is_untyped()
                && cap.kind() == old.kind()
                && old.address() == cap.address()
                && old.untyped_bounds().1 == cap.untyped_bounds().1;
            if exhaust {
                (*source).cap = old.with_untyped_cursor(old.untyped_bounds().1);
            }
            let next = (*source).next();
            (*dest).cap = cap;
            (*dest).previous = source;
            (*dest).next_flags = next as usize | if revocable { 3 } else { 0 };
            (*source).set_next(dest);
            if !next.is_null() {
                (*next).previous = dest;
            }
        }
    }

    pub(crate) unsafe fn move_cap(
        source: *mut CapabilitySlot,
        dest: *mut CapabilitySlot,
        cap: Capability,
    ) {
        // SAFETY: 两个槽有效且不同，dest 为空，所有 MDB 链接有效。
        unsafe {
            (*dest).cap = cap;
            (*dest).previous = (*source).previous;
            (*dest).next_flags = (*source).next_flags;
            if !(*dest).previous.is_null() {
                (*(*dest).previous).set_next(dest);
            }
            if !(*dest).next().is_null() {
                (*(*dest).next()).previous = dest;
            }
            ptr::write(source, CapabilitySlot::new(Capability::NULL));
        }
    }

    pub(crate) unsafe fn swap_caps(a: *mut CapabilitySlot, b: *mut CapabilitySlot) {
        // SAFETY: 两个槽均有效，可能在 MDB 中相邻；交换后逐项修正地址引用。
        unsafe {
            if a == b {
                return;
            }
            ptr::swap(a, b);
            for slot in [a, b] {
                if (*slot).previous == a {
                    (*slot).previous = b;
                } else if (*slot).previous == b {
                    (*slot).previous = a;
                }
                let next = (*slot).next();
                if next == a {
                    (*slot).set_next(b);
                } else if next == b {
                    (*slot).set_next(a);
                }
            }
            for slot in [a, b] {
                if !(*slot).previous.is_null() {
                    (*(*slot).previous).set_next(slot);
                }
                if !(*slot).next().is_null() {
                    (*(*slot).next()).previous = slot;
                }
            }
        }
    }

    pub(crate) unsafe fn has_children<const RAM_BASE: u64>(slot: *mut CapabilitySlot) -> bool {
        // SAFETY: slot 与相邻 MDB 槽有效。
        unsafe { !(*slot).next().is_null() && Self::is_parent::<RAM_BASE>(slot, (*slot).next()) }
    }

    pub(crate) unsafe fn is_parent<const RAM_BASE: u64>(
        parent: *mut CapabilitySlot,
        child: *mut CapabilitySlot,
    ) -> bool {
        // SAFETY: 两个槽和它们的能力均有效。
        unsafe {
            let a = &(*parent).cap;
            let b = &(*child).cap;
            if a.kind() == CapabilityKind::Frame && b.kind() == CapabilityKind::DebugPatch {
                return a.address() == b.address();
            }
            if (*parent).next_flags & 2 == 0 {
                return false;
            }
            if a.is_untyped() {
                let (start, bytes) = a.untyped_bounds();
                return Self::object_physical_address::<RAM_BASE>(b)
                    .is_some_and(|address| address >= start && address - start < bytes);
            }
            if a.kind() != b.kind() || a.address() != b.address() {
                return false;
            }
            match a.kind() {
                CapabilityKind::Endpoint | CapabilityKind::Notification => {
                    a.data() == 0 || (a.data() == b.data() && (*child).next_flags & 1 == 0)
                },
                _ => true,
            }
        }
    }

    pub(crate) unsafe fn final_cap(slot: *mut CapabilitySlot) -> bool {
        // SAFETY: 能力副本在 MDB 中保持相邻，前后链接均有效。
        unsafe {
            let cap = &(*slot).cap;
            for neighbour in [(*slot).previous, (*slot).next()] {
                if !neighbour.is_null()
                    && (*neighbour).cap.kind() == cap.kind()
                    && (*neighbour).cap.address() == cap.address()
                {
                    return false;
                }
            }
            true
        }
    }

    pub(crate) unsafe fn empty_slot(slot: *mut CapabilitySlot) {
        // SAFETY: 对象清理已经完成，只移除有效 MDB 节点。
        unsafe {
            let previous = (*slot).previous;
            let next = (*slot).next();
            if !previous.is_null() {
                (*previous).set_next(next);
            }
            if !next.is_null() {
                (*next).previous = previous;
                (*next).next_flags |= (*slot).next_flags & 1;
            }
            ptr::write(slot, CapabilitySlot::new(Capability::NULL));
        }
    }

    fn object_physical_address<const RAM_BASE: u64>(cap: &Capability) -> Option<u64> {
        match cap.kind() {
            CapabilityKind::Untyped | CapabilityKind::SharedUntyped => Some(cap.untyped_bounds().0),
            CapabilityKind::Frame | CapabilityKind::DebugPatch | CapabilityKind::IrqHandler => {
                Some(cap.address())
            },
            CapabilityKind::Null
            | CapabilityKind::SchedulingControl
            | CapabilityKind::DomainControl
            | CapabilityKind::IrqControl
            | CapabilityKind::AsidControl
            | CapabilityKind::PowerControl => None,
            _ => Some((cap.pointer::<u8>() as u64).wrapping_sub(RAM_BASE)),
        }
    }
}

pub(crate) const fn update_data(
    cap: &Capability,
    data: u64,
    preserve: bool,
) -> Result<Capability, InvocationError> {
    let value = match cap.kind() {
        CapabilityKind::Endpoint | CapabilityKind::Notification => {
            if preserve || cap.data() != 0 {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            data
        },
        CapabilityKind::CNode => {
            let guard = CapData::from(data);
            if guard.guard_size() + cap.size_bits() > 64 {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            let mask =
                if guard.guard_size() == 0 { 0 } else { u64::MAX >> (64 - guard.guard_size()) };
            CapData::cnode(guard.guard() & mask, guard.guard_size()).value()
        },
        _ => cap.data(),
    };
    // SAFETY: 已根据能力种类验证新数据，不改变对象地址或权限。
    Ok(unsafe { cap.with_data(value) })
}

pub(crate) fn mask_rights(cap: &Capability, rights: CapRights) -> Capability {
    let mask = match cap.kind() {
        CapabilityKind::Endpoint | CapabilityKind::PowerControl => CapRights::ALL,
        CapabilityKind::Notification | CapabilityKind::Frame => CapRights::READ | CapRights::WRITE,
        CapabilityKind::Reply => CapRights::GRANT,
        _ => return *cap,
    };
    let reduced = CapRights::from(cap.rights().value() & (rights.value() | !mask.value()));
    // SAFETY: 只减少该能力类型支持的权限，地址、大小和类型专用数据均不改变。
    unsafe {
        Capability::new(
            cap.kind(),
            cap.address(),
            cap.data(),
            reduced,
            cap.size_bits().truncate(),
            cap.device(),
        )
    }
}

impl KernelState {
    pub(crate) unsafe fn invoke_cnode<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        invocation: &Invocation,
    ) -> Result<(), InvocationError> {
        // SAFETY: 所有槽均经精确深度查找；固定槽操作在全部检查完成后提交。
        unsafe {
            let op = CNodeOp::try_from(invocation.label)
                .ok_or_else(|| InvocationError::new(ErrorCode::IllegalOperation))?;
            invocation.require(2, 0)?;
            let dest = capability::lookup_slot(
                &(*invocation.slot).cap,
                invocation.word(0),
                invocation.word(1),
                true,
                false,
            )?;
            match op {
                CNodeOp::Delete => return self.delete_slot::<C, RAM_BASE>(invocation.thread, dest),
                CNodeOp::Revoke => {
                    while Self::has_children::<RAM_BASE>(dest) {
                        self.delete_slot::<C, RAM_BASE>(invocation.thread, (*dest).next())?;
                        self.preemption_point::<C>(invocation.thread)?;
                    }
                    return Ok(());
                },
                CNodeOp::CancelBadgedSends => {
                    let cap = &(*dest).cap;
                    if cap.kind() != CapabilityKind::Endpoint || cap.rights() != CapRights::ALL {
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
            if (*dest).cap.kind() != CapabilityKind::Null {
                return Err(InvocationError::new(ErrorCode::DeleteFirst));
            }
            let source = capability::lookup_slot(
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
                cap = Self::derive_cap::<RAM_BASE>(source, &cap)?;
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
            let pivot = capability::lookup_slot(
                invocation.cap(0),
                invocation.word(3),
                invocation.word(4),
                true,
                true,
            )?;
            let source = capability::lookup_slot(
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
            if dest != source && (*dest).cap.kind() != CapabilityKind::Null {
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

    pub(crate) unsafe fn delete_slot<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        current: *mut Tcb,
        slot: *mut CapabilitySlot,
    ) -> Result<(), InvocationError> {
        // SAFETY: slot 与 MDB 有效，渐进清理把剩余工作保存在 zombie 能力中。
        unsafe { self.delete_slot_inner::<C, RAM_BASE>(current, slot, true) }
    }

    unsafe fn delete_slot_inner<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        current: *mut Tcb,
        slot: *mut CapabilitySlot,
        immediate: bool,
    ) -> Result<(), InvocationError> {
        // SAFETY: 每次降阶后保持 MDB 与 zombie 引用有效；非立即模式不会向下递归。
        unsafe {
            loop {
                let cap = (*slot).cap;
                if cap.kind() == CapabilityKind::Null {
                    return Ok(());
                }
                if cap.kind() != CapabilityKind::Zombie {
                    let final_cap = Self::final_cap(slot);
                    let remainder =
                        self.finalise_cap::<C, RAM_BASE>(current, slot, &cap, final_cap)?;
                    if remainder.kind() == CapabilityKind::Null {
                        Self::empty_slot(slot);
                        return Ok(());
                    }
                    (*slot).cap = remainder;
                }
                // 递归删除可能改写同一槽，返回后须与旧能力比较。
                let zombie = (*slot).cap;
                let base = zombie.pointer::<CapabilitySlot>();
                let count = zombie.data();
                if count == 0 || (count == 1 && base == slot) {
                    Self::empty_slot(slot);
                    return Ok(());
                }
                if immediate {
                    let last = base.add(arch::word_to_usize(count) - 1);
                    self.delete_slot_inner::<C, RAM_BASE>(current, last, false)?;
                    if (*slot).cap == zombie {
                        (*slot).cap = zombie.with_data(count - 1);
                    }
                } else {
                    if base == slot {
                        return Ok(());
                    }
                    Self::swap_caps(base, slot);
                }
                self.preemption_point::<C>(current)?;
            }
        }
    }

    unsafe fn finalise_cap<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        current: *mut Tcb,
        slot: *mut CapabilitySlot,
        cap: &Capability,
        final_cap: bool,
    ) -> Result<Capability, InvocationError> {
        // SAFETY: slot 的能力有效，仅最后一份能力销毁对象和它持有的链接。
        unsafe {
            match cap.kind() {
                CapabilityKind::Endpoint if final_cap => {
                    self.cancel_waiters(Endpoint::wait_queue(cap.pointer()));
                },
                CapabilityKind::Notification if final_cap => {
                    let notification = cap.pointer::<Notification>();
                    self.cancel_waiters(&raw mut (*notification).waiters);
                    if !(*notification).bound.is_null() {
                        (*(*notification).bound).notification = ptr::null_mut();
                        (*notification).bound = ptr::null_mut();
                    }
                    if !(*notification).sc.is_null() {
                        (*(*notification).sc).notification = ptr::null_mut();
                        (*notification).sc = ptr::null_mut();
                    }
                },
                CapabilityKind::Reply if final_cap => {
                    self.cancel_reply(cap.pointer::<Reply>(), true);
                },
                CapabilityKind::SchedulingContext if final_cap => {
                    self.forget_sc::<C>(cap.pointer::<SchedulingContext>());
                },
                CapabilityKind::FpContext if final_cap => {
                    self.detach_fp_context(current, cap.pointer());
                },
                CapabilityKind::DebugContext if final_cap => {
                    self.detach_debug::<C>(current, cap.pointer());
                },
                CapabilityKind::DebugPatch => Self::restore_debug_patch::<C>(slot),
                CapabilityKind::Tcb if final_cap => {
                    let thread = cap.pointer::<Tcb>();
                    if !(*thread).fp.is_null() {
                        self.detach_fp_context(current, (*thread).fp);
                    }
                    if !(*thread).debug.is_null() {
                        self.detach_debug::<C>(current, (*thread).debug);
                    }
                    self.cancel_ipc(thread);
                    if !(*thread).sc.is_null() {
                        (*(*thread).sc).owner = ptr::null_mut();
                        (*thread).sc = ptr::null_mut();
                    }
                    if !(*thread).notification.is_null() {
                        (*(*thread).notification).bound = ptr::null_mut();
                        (*thread).notification = ptr::null_mut();
                    }
                    return Ok(Capability::new(
                        CapabilityKind::Zombie,
                        (&raw mut (*thread).slots).cast::<CapabilitySlot>() as u64,
                        TcbSlot::ALL.len() as u64,
                        CapRights::NONE,
                        cap.size_bits().truncate(),
                        false,
                    ));
                },
                CapabilityKind::CNode if final_cap => {
                    return Ok(Capability::new(
                        CapabilityKind::Zombie,
                        cap.address(),
                        1 << cap.size_bits(),
                        CapRights::NONE,
                        cap.size_bits().truncate(),
                        false,
                    ));
                },
                CapabilityKind::VSpace
                | CapabilityKind::PageTable
                | CapabilityKind::Frame
                | CapabilityKind::AsidPool => {
                    self.finalise_vm::<C, RAM_BASE>(slot, cap, final_cap)?;
                },
                CapabilityKind::IrqHandler if final_cap => {
                    self.finalise_irq::<C, RAM_BASE>(current, cap)?;
                },
                _ => {},
            }
            Ok(Capability::NULL)
        }
    }

    unsafe fn cancel_waiters(&mut self, queue: *mut WaitQueue) {
        // SAFETY: 等待队列有效；取消时逐项移出后再加入就绪队列。
        unsafe {
            while !(*queue).head.is_null() {
                let thread = (*queue).head;
                let fault = (*thread).fault;
                self.cancel_ipc(thread);
                if fault == 0 {
                    (*thread).state = ThreadState::Runnable;
                    self.enqueue_ready(thread);
                }
            }
        }
    }
}

unsafe fn require_source(slot: *mut CapabilitySlot) -> Result<(), InvocationError> {
    // SAFETY: 调用方已完成槽寻址，这里只读取能力类型。
    if unsafe { (*slot).cap.kind() } == CapabilityKind::Null {
        Err(InvocationError::Lookup {
            source: true,
            reason: LookupError::MissingCapability { bits_left: 0 },
        })
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    mod config {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/board.rs"));
    }

    use core::{array, ptr};

    use config::TestBoard;
    use moa_uapi::{CapRights, ErrorCode};

    use super::{Capability, CapabilityKind, CapabilitySlot, Endpoint, mask_rights, update_data};
    use crate::kernel::KernelState;
    use crate::object::{Tcb, TcbSlot};

    #[test]
    fn power_derivations_intersect_rights_and_ignore_cap_data() {
        // SAFETY: 电源能力没有后备对象，构造参数与根任务的初始能力一致。
        let root = unsafe {
            Capability::new(CapabilityKind::PowerControl, 0, 0, CapRights::ALL, 0, false)
        };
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
        let mut slots: [CapabilitySlot; 4] =
            array::from_fn(|_| CapabilitySlot::new(Capability::NULL));
        // SAFETY: 独占对象和四个槽地址固定，派生过程维护 MDB。
        unsafe {
            let cap = Capability::new(
                CapabilityKind::Endpoint,
                ptr::from_mut(&mut endpoint) as u64,
                0,
                CapRights::ALL,
                5,
                false,
            );
            let base = slots.as_mut_ptr();
            (*base).cap = cap;
            (*base).next_flags = 3;
            KernelState::insert_cap(base, base.add(3), cap.with_data(22));
            KernelState::insert_cap(base, base.add(1), cap.with_data(11));
            KernelState::insert_cap(base.add(1), base.add(2), cap.with_data(11));
            assert!(KernelState::has_children::<0>(base.add(1)));
            kernel.delete_slot::<TestBoard, 0>(ptr::null_mut(), base.add(2)).unwrap();
            assert!(!KernelState::has_children::<0>(base.add(1)));
            assert!(KernelState::has_children::<0>(base));
            assert_eq!((*base.add(3)).cap.data(), 22);
            assert_eq!(KernelState::derive_cap::<0>(base, &cap).unwrap(), cap);
            assert_eq!(
                KernelState::derive_cap::<0>(base, &Capability::NULL).unwrap_err().code(),
                ErrorCode::IllegalOperation
            );
        }
    }

    #[test]
    fn deleting_last_tcb_unlinks_fault_endpoint_slots() {
        let mut kernel = KernelState::test_storage();
        let mut endpoint = Endpoint::new();
        let mut thread = Tcb::STOPPED;
        // SAFETY: 线程和端点在整个删除过程中地址稳定，外部槽保活端点。
        unsafe {
            let endpoint_cap = Capability::new(
                CapabilityKind::Endpoint,
                &raw mut endpoint as u64,
                0,
                CapRights::ALL,
                0,
                false,
            );
            let mut source = CapabilitySlot::new(endpoint_cap);
            let mut tcb = CapabilitySlot::new(Capability::new(
                CapabilityKind::Tcb,
                &raw mut thread as u64,
                0,
                CapRights::ALL,
                0,
                false,
            ));
            for index in [TcbSlot::FaultEndpoint, TcbSlot::TimeoutEndpoint, TcbSlot::DebugEndpoint]
            {
                KernelState::insert_cap(
                    &raw mut source,
                    &raw mut thread.slots[index.value()],
                    endpoint_cap,
                );
            }
            kernel.delete_slot::<TestBoard, 0>(ptr::null_mut(), &raw mut tcb).unwrap();
            assert!(thread.slots.iter().all(|slot| slot.cap == Capability::NULL));
            assert_eq!(tcb.cap, Capability::NULL);
            assert_eq!(source.cap, endpoint_cap);
            assert!(source.next().is_null());
        }
    }

    #[test]
    fn deleting_last_cnode_handles_a_self_referential_slot() {
        let mut kernel = KernelState::test_storage();
        let mut slots: [CapabilitySlot; 2] =
            array::from_fn(|_| CapabilitySlot::new(Capability::NULL));
        // SAFETY: CNode 存储是两个有效槽，测试结束前全部对象保持稳定。
        unsafe {
            let cap = Capability::new(
                CapabilityKind::CNode,
                slots.as_mut_ptr() as u64,
                0,
                CapRights::NONE,
                1,
                false,
            );
            let mut external = CapabilitySlot::new(cap);
            KernelState::move_cap(ptr::from_mut(&mut external), slots.as_mut_ptr(), cap);
            kernel.delete_slot::<TestBoard, 0>(ptr::null_mut(), slots.as_mut_ptr()).unwrap();
            assert_eq!(slots[0].cap, Capability::NULL);
            assert_eq!(slots[1].cap, Capability::NULL);
            assert_eq!(external.cap, Capability::NULL);
        }
    }
}
