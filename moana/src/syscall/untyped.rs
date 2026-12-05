// SPDX-License-Identifier: Apache-2.0
//! Untyped 的单调分配与可抢占重置。

use core::mem::size_of;
use core::ptr;

use moa_align::{align_up, floor_log2, is_aligned};
use moa_sizes::Sizes;
use moa_uapi::{CapRights, ErrorCode, LookupError, ObjectType, UntypedOp};

use super::{
    AsidPool, Capability, CapabilityKind, CapabilitySlot, DebugContext, Endpoint, FpContext,
    Invocation, InvocationError, IrqState, KernelEntry, Notification, Refill, Reply,
    SchedulingContext, Tcb, UntypedRegion, lookup_slot,
};
use crate::config::KernelConfig;

struct ObjectLayout {
    size: u64,
    align: u64,
    cap_bits: u8,
}

impl ObjectLayout {
    const fn fixed<T>() -> Self {
        Self { size: size_of::<T>() as u64, align: align_of::<T>() as u64, cap_bits: 0 }
    }

    fn new(
        ty: ObjectType,
        object_arg: u64,
        debug_slots: usize,
        cpu_count: u64,
    ) -> Result<Self, InvocationError> {
        if !matches!(ty, ObjectType::Untyped | ObjectType::SchedContext) && object_arg >= 64 {
            return Err(InvocationError::range(0, 63));
        }
        let bits = match ty {
            ObjectType::Untyped => {
                let min = 1 << ObjectType::MIN_SIZE_BITS;
                let max = 1 << ObjectType::MAX_SIZE_BITS;
                if object_arg > max {
                    return Err(InvocationError::range(min, max));
                }
                if object_arg < min
                    || !is_aligned(object_arg, u64::SZ_8)
                    || (object_arg > UntypedOp::MAX_EXACT_SIZE && !object_arg.is_power_of_two())
                {
                    return Err(InvocationError::argument(ErrorCode::InvalidArgument, 1));
                }
                return Ok(Self { size: object_arg, align: u64::SZ_8, cap_bits: 0 });
            },
            ObjectType::FpContext => return Ok(Self::fixed::<FpContext>()),
            ObjectType::Tcb => return Ok(Self::fixed::<Tcb>()),
            ObjectType::Endpoint => return Ok(Self::fixed::<Endpoint>()),
            ObjectType::Notification => return Ok(Self::fixed::<Notification>()),
            ObjectType::Reply => return Ok(Self::fixed::<Reply>()),
            ObjectType::IrqHandler => return Ok(Self::fixed::<IrqState>()),
            ObjectType::AsidPool => return Ok(Self::fixed::<AsidPool>()),
            ObjectType::IpiSignal => {
                let bytes = cpu_count.div_ceil(64) * u64::SZ_8;
                let size = bytes.max(1 << ObjectType::MIN_SIZE_BITS);
                return Ok(Self { size, ..Self::fixed::<u64>() });
            },
            ObjectType::DebugContext => {
                if debug_slots == 0 {
                    return Err(InvocationError::new(ErrorCode::IllegalOperation));
                }
                return Ok(Self {
                    size: DebugContext::bytes(debug_slots) as u64,
                    ..Self::fixed::<DebugContext>()
                });
            },
            ObjectType::SchedContext => {
                let layout = Self::fixed::<SchedulingContext>();
                let refill_bytes = size_of::<Refill>() as u64;
                let max = ((1 << ObjectType::MAX_SIZE_BITS) - layout.size) / refill_bytes;
                if !(SchedulingContext::MIN_REFILLS..=max).contains(&object_arg) {
                    return Err(InvocationError::range(SchedulingContext::MIN_REFILLS, max));
                }
                return Ok(Self { size: layout.size + object_arg * refill_bytes, ..layout });
            },
            ObjectType::CNode => {
                if object_arg == 0 {
                    return Err(InvocationError::argument(ErrorCode::InvalidArgument, 1));
                }
                object_arg + u64::from(floor_log2(size_of::<CapabilitySlot>()))
            },
            ObjectType::VSpace | ObjectType::PageTable | ObjectType::Page4K => 12,
            ObjectType::Page2M => 21,
            ObjectType::Page1G => 30,
        };
        if bits > u64::from(ObjectType::MAX_SIZE_BITS) {
            return Err(InvocationError::range(0, u64::from(ObjectType::MAX_SIZE_BITS)));
        }
        let size = 1 << bits;
        let cap_bits =
            u8::try_from(if ty == ObjectType::CNode { object_arg } else { bits }).unwrap();
        Ok(Self { size, align: size, cap_bits })
    }
}

impl<C: KernelConfig, const RAM_BASE: u64> KernelEntry<'_, C, RAM_BASE> {
    pub(crate) unsafe fn invoke_untyped(
        &mut self,
        invocation: &Invocation,
    ) -> Result<(), InvocationError> {
        // SAFETY: 调用描述已验证目标和附带能力，所有内存均由 Untyped 独占持有。
        unsafe {
            if invocation.label != UntypedOp::Retype.value() {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            invocation.require(7, 1)?;
            let ty = ObjectType::try_from(invocation.word(0))
                .ok_or_else(|| InvocationError::argument(ErrorCode::InvalidArgument, 0))?;
            let layout = ObjectLayout::new(
                ty,
                invocation.word(1),
                self.context.debug.slot_counts.slot_count(),
                self.topology.cpus.len() as u64,
            )?;
            let alignment = invocation.word(6);
            if alignment > 1 << ObjectType::MAX_SIZE_BITS {
                return Err(InvocationError::range(0, 1 << ObjectType::MAX_SIZE_BITS));
            }
            if alignment != 0 && !alignment.is_power_of_two() {
                return Err(InvocationError::argument(ErrorCode::InvalidArgument, 6));
            }
            // 清零和派生均可推进源槽游标，整批对象使用进入调用时的父能力。
            let cap = (*invocation.slot).cap;
            if (cap.device() || cap.kind() == CapabilityKind::SharedUntyped)
                && !matches!(
                    ty,
                    ObjectType::Untyped
                        | ObjectType::Page4K
                        | ObjectType::Page2M
                        | ObjectType::Page1G
                )
            {
                return Err(InvocationError::argument(ErrorCode::InvalidArgument, 0));
            }
            let depth = invocation.word(3);
            if depth > 64 {
                return Err(InvocationError::range(0, 64));
            }
            let root = if depth == 0 {
                invocation.cap(0)
            } else {
                &(*lookup_slot(invocation.cap(0), invocation.word(2), depth, true, false)?).cap
            };
            if root.kind() != CapabilityKind::CNode {
                return Err(InvocationError::Lookup {
                    source: false,
                    reason: LookupError::InvalidRoot,
                });
            }
            let offset = invocation.word(4);
            let count = invocation.word(5);
            let slots = 1u64 << root.size_bits();
            if offset >= slots {
                return Err(InvocationError::range(0, slots - 1));
            }
            if !(1..=UntypedOp::MAX_OBJECTS).contains(&count) {
                return Err(InvocationError::range(1, UntypedOp::MAX_OBJECTS));
            }
            if count > slots - offset {
                return Err(InvocationError::range(1, slots - offset));
            }
            for index in offset..offset + count {
                if (*root.pointer::<CapabilitySlot>().add(usize::try_from(index).unwrap()))
                    .cap
                    .kind()
                    != CapabilityKind::Null
                {
                    return Err(InvocationError::new(ErrorCode::DeleteFirst));
                }
            }
            let reset = !Self::has_children(invocation.slot);
            let cursor = if reset { 0 } else { cap.untyped_cursor() };
            let (base, total) = cap.untyped_bounds();
            let align = layout.align.max(alignment);
            let start = align_up(base + cursor, align) - base;
            let stride = align_up(layout.size, align);
            let bytes = (count - 1) * stride + layout.size;
            if start > total || bytes > total - start {
                return Err(InvocationError::argument(ErrorCode::NotEnoughMemory, total - cursor));
            }
            let next = start + bytes;
            if !cap.device() && cap.kind() == CapabilityKind::Untyped {
                self.clear_untyped(invocation.slot, &cap, base, reset, next)?;
            }
            for index in 0..count {
                let physical = base + start + index * stride;
                let created = Self::create_object(ty, physical, &layout, &cap);
                let dest =
                    root.pointer::<CapabilitySlot>().add(usize::try_from(offset + index).unwrap());
                Self::insert_cap(invocation.slot, dest, created);
            }
            (*invocation.slot).cap = cap.with_untyped_cursor(next);
            self.syscall.result[0] = next;
            self.syscall.result_len = 1;
            Ok(())
        }
    }

    unsafe fn clear_untyped(
        &mut self,
        slot: *mut CapabilitySlot,
        cap: &Capability,
        base: u64,
        reset: bool,
        next: u64,
    ) -> Result<(), InvocationError> {
        let address = base.wrapping_add(RAM_BASE) as *mut u8;
        // SAFETY: 只有私有 Untyped 进入此处，重置前已确认没有子对象。
        // 每次抢占前保存清零进度，返回后由系统调用重新校验能力与目标槽。
        unsafe {
            let region = (cap.size_bits() == 0).then(|| &mut *cap.pointer::<UntypedRegion>());
            if reset {
                let cursor = cap.untyped_cursor();
                let mut remaining = region.as_ref().map_or(cursor, |r| r.initialized.min(cursor));
                while remaining != 0 {
                    let chunk = remaining.min(u64::SZ_4K);
                    remaining -= chunk;
                    ptr::write_bytes(
                        address.add(usize::try_from(remaining).unwrap()),
                        0,
                        chunk as usize,
                    );
                    (*slot).cap = cap.with_untyped_cursor(remaining);
                    self.preemption_point()?;
                }
            }
            if let Some(region) = region {
                while region.initialized < next {
                    let chunk = (next - region.initialized).min(u64::SZ_4K);
                    ptr::write_bytes(
                        address.add(usize::try_from(region.initialized).unwrap()),
                        0,
                        chunk as usize,
                    );
                    region.initialized += chunk;
                    self.preemption_point()?;
                }
            }
        }
        Ok(())
    }

    unsafe fn create_object(
        ty: ObjectType,
        physical: u64,
        layout: &ObjectLayout,
        parent: &Capability,
    ) -> Capability {
        // SAFETY: 物理范围已经对齐、清零并检查为独占，尚无能力指向此新对象。
        unsafe {
            let address = physical.wrapping_add(RAM_BASE);
            let kind = match ty {
                ObjectType::Untyped => {
                    return Capability::child_untyped(parent, physical, layout.size);
                },
                ObjectType::Tcb => {
                    ptr::write(address as *mut Tcb, Tcb::STOPPED);
                    CapabilityKind::Tcb
                },
                ObjectType::Endpoint => {
                    ptr::write(address as *mut Endpoint, Endpoint::new());
                    CapabilityKind::Endpoint
                },
                ObjectType::Notification => {
                    ptr::write(address as *mut Notification, Notification::new());
                    CapabilityKind::Notification
                },
                ObjectType::Reply => {
                    ptr::write(address as *mut Reply, Reply::new());
                    CapabilityKind::Reply
                },
                ObjectType::SchedContext => {
                    let refills = (address as *mut SchedulingContext).add(1).cast::<Refill>();
                    let capacity = (usize::try_from(layout.size).unwrap()
                        - size_of::<SchedulingContext>())
                        / size_of::<Refill>();
                    ptr::write(
                        address as *mut SchedulingContext,
                        SchedulingContext::new(refills, capacity),
                    );
                    return Capability::new(
                        CapabilityKind::SchedulingContext,
                        address,
                        capacity as u64,
                        CapRights::ALL,
                        0,
                        parent.device(),
                    );
                },
                ObjectType::DebugContext => {
                    DebugContext::init(
                        address as *mut DebugContext,
                        usize::try_from(layout.size).unwrap(),
                    );
                    CapabilityKind::DebugContext
                },
                // 私有 Untyped 已清零，初始寄存器为零且没有绑定线程。
                ObjectType::FpContext => CapabilityKind::FpContext,
                // 清零已初始化空通知槽，其他对外关联在配置时建立。
                ObjectType::IrqHandler => CapabilityKind::UnconfiguredIrqHandler,
                ObjectType::IpiSignal => CapabilityKind::UnconfiguredIpiSignal,
                ObjectType::AsidPool => CapabilityKind::UnconfiguredAsidPool,
                ObjectType::CNode => CapabilityKind::CNode,
                ObjectType::VSpace => CapabilityKind::VSpace,
                ObjectType::PageTable => CapabilityKind::PageTable,
                ObjectType::Page4K | ObjectType::Page2M | ObjectType::Page1G => {
                    CapabilityKind::Frame
                },
            };
            let address = if kind == CapabilityKind::Frame { physical } else { address };
            Capability::new(kind, address, 0, CapRights::ALL, layout.cap_bits, parent.device())
        }
    }
}

#[cfg(test)]
mod tests {
    use core::{array, ptr};

    use moa_sizes::Sizes;
    use moa_uapi::{CapRights, ErrorCode, IpcBuffer, ObjectType, PhysRange, UntypedOp};

    use super::{
        Capability, CapabilityKind, CapabilitySlot, Invocation, InvocationError, ObjectLayout,
        Refill, SchedulingContext, Tcb, UntypedRegion,
    };
    use crate::config::KernelConfig;
    use crate::kernel::KernelState;
    use crate::syscall::{KernelEntry, TcbSlot};

    #[repr(C, align(4096))]
    struct Page([u8; usize::SZ_4K]);

    #[test]
    fn ipi_signal_layout_uses_exact_mask_bytes_with_a_16_byte_minimum() {
        for (cpus, bytes) in [(1, 16), (64, 16), (65, 16), (128, 16), (129, 24), (193, 32)] {
            let layout = ObjectLayout::new(ObjectType::IpiSignal, 0, 0, cpus).unwrap();
            assert_eq!(layout.size, bytes);
            assert_eq!(layout.align, u64::SZ_8);
        }
    }

    #[test]
    fn sched_context_layout_uses_exact_refill_count() {
        let header = size_of::<SchedulingContext>() as u64;
        let refill = size_of::<Refill>() as u64;
        let max = ((1 << ObjectType::MAX_SIZE_BITS) - header) / refill;
        for count in [2, 3, 65, max] {
            let layout = ObjectLayout::new(ObjectType::SchedContext, count, 0, 1).unwrap();
            assert_eq!(layout.size, header + count * refill);
            assert_eq!(layout.align, align_of::<SchedulingContext>() as u64);
        }
        for count in [0, 1, max + 1, u64::MAX] {
            assert_eq!(
                ObjectLayout::new(ObjectType::SchedContext, count, 0, 1).err(),
                Some(InvocationError::range(2, max)),
            );
        }
    }

    unsafe fn retype<C: KernelConfig>(
        kernel: &mut KernelEntry<'_, C, 0>,
        source: *mut CapabilitySlot,
        slots: &mut [CapabilitySlot; 8],
        object: (ObjectType, u64, u64),
        offset: u64,
        count: u64,
    ) -> Result<u64, InvocationError> {
        let mut buffer = Page([0; usize::SZ_4K]);
        let mut thread = Tcb::STOPPED;
        // SAFETY: 根节点、调用线程和 IPC 页在此次调用期间有效，目标槽在整个测试中保活。
        unsafe {
            let root = Capability::new(
                CapabilityKind::CNode,
                slots.as_mut_ptr() as u64,
                0,
                CapRights::ALL,
                3,
                false,
            );
            let mut root_slot = CapabilitySlot::new(root);
            let ipc = ptr::from_mut(&mut buffer).cast::<IpcBuffer>();
            thread.slots[TcbSlot::IpcBuffer.value()] = CapabilitySlot::new(Capability::new(
                CapabilityKind::Frame,
                ipc as u64,
                0,
                CapRights::ALL,
                12,
                false,
            ));
            thread.buffer_ptr = ipc;
            let (ty, object_arg, align) = object;
            (*ipc).msg[4] = offset;
            (*ipc).msg[5] = count;
            (*ipc).msg[6] = align;
            thread.frame.user.x[2] = ty.value();
            thread.frame.user.x[3] = object_arg;
            let invocation = Invocation {
                thread: ptr::from_mut(&mut thread),
                slot: source,
                label: UntypedOp::Retype.value(),
                length: 7,
                extra: [ptr::from_mut(&mut root_slot), ptr::null_mut(), ptr::null_mut()],
                extra_count: 1,
            };
            kernel.invoke_untyped(&invocation)?;
            assert_eq!(kernel.syscall.result_len, 1);
            Ok(kernel.syscall.result[0])
        }
    }

    #[test]
    fn child_untyped_preserves_exact_bounds_and_cursor() {
        let mut memory = Page([0xa5; usize::SZ_4K]);
        let base = memory.0.as_mut_ptr() as u64;
        let mut region = UntypedRegion::new(PhysRange::new(base, base + u64::SZ_4K));
        let mut slots = array::from_fn(|_| CapabilitySlot::new(Capability::NULL));
        let mut children = array::from_fn(|_| CapabilitySlot::new(Capability::NULL));
        let mut global = KernelState::test_storage();
        let mut kernel = KernelState::test_entry(&mut global);
        // SAFETY: 本测试独占后备页、区间描述符和两个存活的槽表。
        unsafe {
            let mut root = CapabilitySlot::new(Capability::new(
                CapabilityKind::Untyped,
                &raw mut region as u64,
                0,
                CapRights::ALL,
                0,
                false,
            ));
            let child = |size, align| (ObjectType::Untyped, size, align);
            assert_eq!(retype(&mut kernel, &raw mut root, &mut slots, child(40, 0), 0, 2), Ok(80));
            assert_eq!(slots[0].cap.untyped_bounds(), (base, 40));
            assert_eq!(slots[1].cap.untyped_bounds(), (base + 40, 40));
            assert_eq!(
                retype(&mut kernel, &raw mut slots[0], &mut children, child(16, 0), 0, 1),
                Ok(16)
            );
            assert_eq!(
                retype(&mut kernel, &raw mut slots[0], &mut children, child(24, 0), 1, 1),
                Ok(40)
            );
            assert_eq!(children[1].cap.untyped_bounds(), (base + 16, 24));
            assert_eq!(slots[0].cap.untyped_bounds(), (base, 40));
            assert_eq!(
                retype(&mut kernel, &raw mut slots[0], &mut children, child(16, 0), 2, 1),
                Err(InvocationError::argument(ErrorCode::NotEnoughMemory, 0))
            );
            kernel.delete_slot(&raw mut children[0]).unwrap();
            kernel.delete_slot(&raw mut children[1]).unwrap();
            assert_eq!(
                retype(&mut kernel, &raw mut slots[0], &mut children, child(40, 0), 0, 1),
                Ok(40)
            );
            assert_eq!(children[0].cap.untyped_bounds(), (base, 40));
            assert_eq!(
                retype(&mut kernel, &raw mut root, &mut slots, child(17, 0), 2, 1),
                Err(InvocationError::argument(ErrorCode::InvalidArgument, 1))
            );
            assert_eq!(
                retype(&mut kernel, &raw mut root, &mut slots, child(40, 24), 2, 1),
                Err(InvocationError::argument(ErrorCode::InvalidArgument, 6))
            );
            assert_eq!(
                retype(&mut kernel, &raw mut root, &mut slots, child(40, 64), 2, 2),
                Ok(232)
            );
            assert_eq!(slots[2].cap.untyped_bounds(), (base + 128, 40));
            assert_eq!(slots[3].cap.untyped_bounds(), (base + 192, 40));
        }
    }

    #[test]
    fn interrupted_reset_records_progress_before_installing_any_capability() {
        let mut memory = Page([0xa5; usize::SZ_4K]);
        let mut slots = array::from_fn(|_| CapabilitySlot::new(Capability::NULL));
        let mut global = KernelState::test_storage();
        let mut kernel = KernelState::test_entry(&mut global);
        kernel.sched.reschedule = true;
        // SAFETY: 本测试独占对齐的页、源能力和目标槽。
        unsafe {
            let physical = memory.0.as_mut_ptr() as u64;
            let cap = Capability::new(
                CapabilityKind::Untyped,
                physical,
                u64::SZ_4K,
                CapRights::ALL,
                12,
                false,
            );
            let mut untyped = CapabilitySlot::new(cap);
            kernel.syscall.operation_steps = 99;
            assert!(
                retype(&mut kernel, &raw mut untyped, &mut slots, (ObjectType::Page4K, 0, 0), 0, 1)
                    .is_err()
            );
            assert!(kernel.syscall.preempted);
            assert_eq!(untyped.cap.data(), 0);
            assert_eq!(slots[0].cap, Capability::NULL);
            assert!(memory.0.iter().all(|byte| *byte == 0));
            kernel.syscall.preempted = false;
            assert_eq!(
                retype(&mut kernel, &raw mut untyped, &mut slots, (ObjectType::Page4K, 0, 0), 0, 1),
                Ok(u64::SZ_4K)
            );
            assert_eq!(slots[0].cap.address(), physical);
        }
    }

    #[test]
    fn private_region_reports_padding_and_restarts_after_children_are_deleted() {
        fn check<C: KernelConfig>(mut kernel: KernelEntry<'_, C, 0>) {
            let mut pages: [Page; 3] = array::from_fn(|_| Page([0xa5; usize::SZ_4K]));
            let mut slots = array::from_fn(|_| CapabilitySlot::new(Capability::NULL));
            let base = pages.as_mut_ptr() as u64;
            let mut region = UntypedRegion::new(PhysRange::new(base, base + 3 * u64::SZ_4K));
            let size = size_of::<Tcb>() as u64;
            // SAFETY: 连续三页属于同一区间，常驻描述符、源槽和目标槽均保活至测试结束。
            unsafe {
                let cap = Capability::new(
                    CapabilityKind::Untyped,
                    &raw mut region as u64,
                    0,
                    CapRights::ALL,
                    0,
                    false,
                );
                let mut source = CapabilitySlot::new(cap);
                let src = &raw mut source;
                kernel.sched.reschedule = true;
                kernel.syscall.operation_steps = 99;
                assert!(
                    retype(&mut kernel, src, &mut slots, (ObjectType::Tcb, 0, 0), 0, 2).is_err()
                );
                assert!(kernel.syscall.preempted);
                assert_eq!(region.initialized, 2 * size);
                assert_eq!(source.cap.data(), 0);
                assert_eq!(slots[0].cap, Capability::NULL);
                kernel.syscall.preempted = false;
                assert_eq!(
                    retype(&mut kernel, src, &mut slots, (ObjectType::Tcb, 0, 0), 0, 2),
                    Ok(2 * size)
                );
                assert_eq!(slots[1].cap.address(), base + size);
                assert_eq!(pages[0].0[2 * size_of::<Tcb>()], 0xa5);
                let before = source.cap;
                let failure =
                    retype(&mut kernel, src, &mut slots, (ObjectType::Page4K, 0, 0), 2, 3);
                assert_eq!(
                    failure,
                    Err(InvocationError::argument(
                        ErrorCode::NotEnoughMemory,
                        3 * u64::SZ_4K - 2 * size
                    ))
                );
                assert_eq!(source.cap, before);
                assert_eq!(slots[2].cap, Capability::NULL);
                assert_eq!(
                    retype(&mut kernel, src, &mut slots, (ObjectType::Page4K, 0, 0), 2, 2),
                    Ok(3 * u64::SZ_4K)
                );
                assert_eq!(slots[2].cap.address(), base + u64::SZ_4K);
                assert!(pages[2].0.iter().all(|&byte| byte == 0));
                for slot in &mut slots[..4] {
                    kernel.delete_slot(slot).unwrap();
                }
                let mut copy = CapabilitySlot::new(Capability::NULL);
                let derived = KernelEntry::<C, 0>::derive_cap(src, &source.cap).unwrap();
                KernelEntry::<C, 0>::insert_cap(src, &raw mut copy, derived);
                assert!(KernelEntry::<C, 0>::has_children(src));
                assert_eq!(source.cap.data(), 3 * u64::SZ_4K);
                assert_eq!(
                    retype(&mut kernel, &raw mut copy, &mut slots, (ObjectType::Tcb, 0, 0), 0, 1),
                    Ok(size)
                );
                kernel.delete_slot(&raw mut copy).unwrap();
                assert!(KernelEntry::<C, 0>::has_children(src));
                kernel.delete_slot(&raw mut slots[0]).unwrap();
                assert_eq!(
                    retype(&mut kernel, src, &mut slots, (ObjectType::Tcb, 0, 0), 0, 1),
                    Ok(size)
                );
            }
        }

        let mut global = KernelState::test_storage();
        check(KernelState::test_entry(&mut global));
    }

    #[test]
    fn large_frames_align_the_physical_address_inside_a_device_region() {
        for (size, ty) in [(u64::SZ_2M, ObjectType::Page2M), (u64::SZ_1G, ObjectType::Page1G)] {
            let mut global = KernelState::test_storage();
            let mut kernel = KernelState::test_entry(&mut global);
            let mut region = UntypedRegion::new(PhysRange::new(size - u64::SZ_4K, 2 * size));
            let mut slots = array::from_fn(|_| CapabilitySlot::new(Capability::NULL));
            // SAFETY: 设备页只发布物理地址；描述符和能力槽由测试独占。
            unsafe {
                let cap = Capability::new(
                    CapabilityKind::Untyped,
                    &raw mut region as u64,
                    0,
                    CapRights::ALL,
                    0,
                    true,
                );
                let mut source = CapabilitySlot::new(cap);
                assert_eq!(
                    retype(&mut kernel, &raw mut source, &mut slots, (ty, 0, 0), 0, 1),
                    Ok(size + u64::SZ_4K)
                );
                assert_eq!(slots[0].cap.address(), size);
                assert_eq!(region.initialized, 0);
            }
        }
    }
}
