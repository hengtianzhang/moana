// SPDX-License-Identifier: Apache-2.0
//! Untyped 的单调分配与可抢占重置。

use core::mem::size_of;
use core::ptr;

use moa_sizes::Sizes;
use moa_uapi::{
    BootMemoryKind, CapRights, ErrorCode, LookupError, ObjectType, PhysAddr, PhysRange, UntypedOp,
};

use super::{
    AsidPool, AsidPoolCap, DebugContext, Endpoint, FpContext, FrameCap, IpiSignalCap,
    IrqHandlerCap, IrqState, Mapping, Notification, Refill, Reply, SchedulingContext, Tcb, TcbCap,
};
use crate::arch;
use crate::config::KernelConfig;
use crate::kernel::{CapAddress, CapabilityKind, CapabilitySlot, KernelState, RawCap, lookup_slot};
use crate::syscall::{Invocation, InvocationError};

/// 初始 Untyped 的常驻描述符，同一区间的能力副本共用首次清零进度。
pub(crate) struct UntypedRegion {
    range: PhysRange,
    /// 私有 RAM 从起点到此偏移已完成首次清零，已分配的前缀在重用时另行重置。
    initialized: u64,
}

impl UntypedRegion {
    pub(crate) const fn new(range: PhysRange) -> Self {
        Self { range, initialized: 0 }
    }
}

impl RawCap {
    const UNTYPED_SIZE_SHIFT: u32 = 48;
    const UNTYPED_SIZE_MASK: u64 = 0x3f;
    const UNTYPED_DEVICE_BIT: u64 = 1 << 54;

    const EXACT_UNTYPED: u8 = 1;
    // Untyped 的大小编码只使用 0、1 和 35–47，保留其中的第 4 位给共享属性。
    const SHARED_UNTYPED_BIT: u8 = 1 << 4;

    /// 建立指向启动区间描述符的 Untyped。
    ///
    /// # Safety
    /// region 须指向本核持有的常驻描述符，内存类型须与该区间一致。
    pub(crate) unsafe fn initial_untyped(region: PhysAddr, memory: BootMemoryKind) -> Self {
        let shared = if memory == BootMemoryKind::Shared { Self::SHARED_UNTYPED_BIT } else { 0 };
        let address_payload = CapAddress::phys_to_payload(region);
        // SAFETY: 描述符在能力存续期间有效，大小编码零表示描述符。
        unsafe { Self::new_untyped(address_payload, 0, shared, memory == BootMemoryKind::Device) }
    }

    /// # Safety
    /// 地址字段须已按来源转换，数据、大小和设备属性须符合 Untyped 的不变量。
    const unsafe fn new_untyped(address_payload: u64, data: u64, bits: u8, device: bool) -> Self {
        let payload = address_payload
            | ((bits as u64 & Self::UNTYPED_SIZE_MASK) << Self::UNTYPED_SIZE_SHIFT)
            | if device { Self::UNTYPED_DEVICE_BIT } else { 0 };
        // SAFETY: 调用方保证 Untyped 私有编码与后备区间一致。
        unsafe { Self::new(CapabilityKind::Untyped, CapRights::ALL, payload, data) }
    }

    const fn untyped_encoded_size(&self) -> u64 {
        (self.meta_payload() >> Self::UNTYPED_SIZE_SHIFT) & Self::UNTYPED_SIZE_MASK
    }

    const fn untyped_size_bits(&self) -> u64 {
        self.untyped_encoded_size() & !(Self::SHARED_UNTYPED_BIT as u64)
    }

    const fn untyped_shared_bit(&self) -> u8 {
        self.untyped_encoded_size().truncate::<u8>() & Self::SHARED_UNTYPED_BIT
    }

    const fn untyped_is_device(&self) -> bool {
        self.meta_payload() & Self::UNTYPED_DEVICE_BIT != 0
    }

    /// 创建子 Untyped。能装入 32 位的长度和游标均按 8 字节计，放在同一个数据字内。
    ///
    /// # Safety
    /// 父能力须为 Untyped，物理范围须由 Retype 验证。超过精确编码上限的大小必须为 2 的幂。
    unsafe fn child_untyped(&self, physical: PhysAddr, size: u64) -> Self {
        let (bits, data) = if size <= UntypedOp::MAX_EXACT_SIZE {
            (Self::EXACT_UNTYPED, (size / u64::SZ_8) << u32::BITS)
        } else {
            (size.trailing_zeros().truncate(), 0)
        };
        // SAFETY: 范围已由 Retype 验证，内存类型沿用父能力。
        unsafe {
            Self::new_untyped(
                CapAddress::phys_to_payload(physical),
                data,
                bits | self.untyped_shared_bit(),
                self.untyped_is_device(),
            )
        }
    }

    /// Untyped 的物理起点和字节数。大小位为零表示初始区间描述符。
    pub(super) fn untyped_bounds(&self) -> (u64, u64) {
        match self.untyped_size_bits() {
            0 => {
                // SAFETY: 初始能力的区间边界在启动时写定，描述符由本核保活。
                let range = unsafe { &(*CapAddress::pointer::<UntypedRegion>(self)).range };
                (range.start.value(), range.end.value() - range.start.value())
            },
            bits if bits == u64::from(Self::EXACT_UNTYPED) => {
                (CapAddress::value(self), (self.data() >> u32::BITS) * u64::SZ_8)
            },
            bits => (CapAddress::value(self), 1 << bits),
        }
    }

    fn untyped_cursor(&self) -> u64 {
        if self.untyped_size_bits() == u64::from(Self::EXACT_UNTYPED) {
            (self.data() & u64::from(u32::MAX)) * u64::SZ_8
        } else {
            self.data()
        }
    }

    /// 更新字节游标。
    ///
    /// # Safety
    /// 能力须为 Untyped，游标按 8 字节对齐且不超过其长度。
    #[must_use]
    pub(super) unsafe fn with_untyped_cursor(&self, cursor: u64) -> Self {
        let data = if self.untyped_size_bits() == u64::from(Self::EXACT_UNTYPED) {
            (self.data() & !u64::from(u32::MAX)) | (cursor / u64::SZ_8)
        } else {
            cursor
        };
        // SAFETY: 保留能力的长度编码，游标由调用方校验。
        unsafe { self.with_data(data) }
    }
}

const _: () = {
    assert!(RawCap::EXACT_UNTYPED & RawCap::SHARED_UNTYPED_BIT == 0);
    let mut bits = UntypedOp::MAX_EXACT_SIZE.ilog2() + 1;
    while bits <= ObjectType::MAX_SIZE_BITS {
        assert!(bits & RawCap::SHARED_UNTYPED_BIT as u32 == 0);
        bits += 1;
    }
};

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
                    || !moa_align::is_aligned(object_arg, u64::SZ_8)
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
                object_arg + u64::from(moa_align::floor_log2(size_of::<CapabilitySlot>()))
            },
            ObjectType::VSpace | ObjectType::PageTable | ObjectType::Page4K => 12,
            ObjectType::Page2M => 21,
            ObjectType::Page1G => 30,
        };
        if bits > u64::from(ObjectType::MAX_SIZE_BITS) {
            return Err(InvocationError::range(0, u64::from(ObjectType::MAX_SIZE_BITS)));
        }
        let size = 1 << bits;
        let cap_bits = if ty == ObjectType::CNode { object_arg } else { bits }.truncate();
        Ok(Self { size, align: size, cap_bits })
    }
}

impl KernelState {
    pub(crate) unsafe fn invoke_untyped<C: KernelConfig, const RAM_BASE: u64>(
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
            let private = !cap.untyped_is_device() && cap.untyped_shared_bit() == 0;
            if !private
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
            let mut root = invocation.cap(0);
            if depth != 0 {
                let index = invocation.word(2);
                root = &(*lookup_slot(root, index, depth, true, false)?).cap;
            }
            if !root.is_kind(CapabilityKind::CNode) {
                return Err(InvocationError::Lookup {
                    source: false,
                    reason: LookupError::InvalidRoot,
                });
            }
            let offset = invocation.word(4);
            let count = invocation.word(5);
            let slots = 1u64 << root.cnode_radix();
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
                let slot =
                    CapAddress::pointer::<CapabilitySlot>(root).add(arch::word_to_usize(index));
                if !(*slot).cap.is_empty() {
                    return Err(InvocationError::new(ErrorCode::DeleteFirst));
                }
            }
            let reset = !Self::has_children::<RAM_BASE>(invocation.slot);
            let cursor = if reset { 0 } else { cap.untyped_cursor() };
            let (base, total) = cap.untyped_bounds();
            let align = layout.align.max(alignment);
            let start = moa_align::align_up(base + cursor, align) - base;
            let stride = moa_align::align_up(layout.size, align);
            let bytes = (count - 1) * stride + layout.size;
            if start > total || bytes > total - start {
                return Err(InvocationError::argument(ErrorCode::NotEnoughMemory, total - cursor));
            }
            let next = start + bytes;
            if private {
                self.clear_untyped::<C, RAM_BASE>(
                    invocation.thread,
                    invocation.slot,
                    &cap,
                    base,
                    reset,
                    next,
                )?;
            }
            for index in 0..count {
                let physical = base + start + index * stride;
                let created = Self::create_object::<RAM_BASE>(ty, physical, &layout, &cap);
                let dest = CapAddress::pointer::<CapabilitySlot>(root)
                    .add(arch::word_to_usize(offset + index));
                Self::insert_cap(invocation.slot, dest, created);
            }
            (*invocation.slot).cap = cap.with_untyped_cursor(next);
            self.syscall.result[0] = next;
            self.syscall.result_len = 1;
            Ok(())
        }
    }

    unsafe fn clear_untyped<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        current: *mut Tcb,
        slot: *mut CapabilitySlot,
        cap: &RawCap,
        base: u64,
        reset: bool,
        next: u64,
    ) -> Result<(), InvocationError> {
        let address = base.wrapping_add(RAM_BASE) as *mut u8;
        // SAFETY: 只有私有 Untyped 进入此处，重置前已确认没有子对象。
        // 每次抢占前保存清零进度，返回后由系统调用重新校验能力与目标槽。
        unsafe {
            let region = (cap.untyped_encoded_size() == 0)
                .then(|| &mut *CapAddress::pointer::<UntypedRegion>(cap));
            if reset {
                let cursor = cap.untyped_cursor();
                let mut remaining = region.as_ref().map_or(cursor, |r| r.initialized.min(cursor));
                while remaining != 0 {
                    let chunk = remaining.min(u64::SZ_4K);
                    remaining -= chunk;
                    ptr::write_bytes(
                        address.add(arch::word_to_usize(remaining)),
                        0,
                        chunk as usize,
                    );
                    (*slot).cap = cap.with_untyped_cursor(remaining);
                    self.preemption_point::<C>(current)?;
                }
            }
            if let Some(region) = region {
                while region.initialized < next {
                    let chunk = (next - region.initialized).min(u64::SZ_4K);
                    ptr::write_bytes(
                        address.add(arch::word_to_usize(region.initialized)),
                        0,
                        chunk as usize,
                    );
                    region.initialized += chunk;
                    self.preemption_point::<C>(current)?;
                }
            }
        }
        Ok(())
    }

    unsafe fn create_object<const RAM_BASE: u64>(
        ty: ObjectType,
        physical: u64,
        layout: &ObjectLayout,
        parent: &RawCap,
    ) -> RawCap {
        // SAFETY: 范围已对齐并通过内存类型检查，需要清零的私有范围已清零。
        unsafe {
            let address = physical.wrapping_add(RAM_BASE);
            let physical = PhysAddr::from(physical);
            let device = parent.untyped_is_device();
            let kind = match ty {
                ObjectType::Untyped => {
                    return parent.child_untyped(physical, layout.size);
                },
                ObjectType::Tcb => {
                    ptr::write(address as *mut Tcb, Tcb::STOPPED);
                    return TcbCap::new_tcb(physical).into_raw();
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
                    let capacity = (arch::word_to_usize(layout.size)
                        - size_of::<SchedulingContext>())
                        / size_of::<Refill>();
                    ptr::write(
                        address as *mut SchedulingContext,
                        SchedulingContext::new(refills, capacity),
                    );
                    return CapAddress::new_cap_from_phys(
                        CapabilityKind::SchedContext,
                        physical,
                        capacity as u64,
                        CapRights::ALL,
                    );
                },
                ObjectType::DebugContext => {
                    DebugContext::init(
                        address as *mut DebugContext,
                        arch::word_to_usize(layout.size),
                    );
                    CapabilityKind::DebugContext
                },
                // 私有 Untyped 已清零，初始寄存器为零且没有绑定线程。
                ObjectType::FpContext => CapabilityKind::FpContext,
                ObjectType::IrqHandler => {
                    return IrqHandlerCap::new_unconfigured(CapAddress::phys_to_payload(physical))
                        .into_raw();
                },
                ObjectType::IpiSignal => {
                    return IpiSignalCap::new_unconfigured(CapAddress::phys_to_payload(physical))
                        .into_raw();
                },
                ObjectType::AsidPool => {
                    return AsidPoolCap::new_unconfigured(CapAddress::phys_to_payload(physical))
                        .into_raw();
                },
                ObjectType::CNode => {
                    return RawCap::new_cnode(physical, 0, CapRights::ALL, layout.cap_bits);
                },
                ObjectType::VSpace => CapabilityKind::VSpace,
                ObjectType::PageTable => CapabilityKind::PageTable,
                ObjectType::Page4K | ObjectType::Page2M | ObjectType::Page1G => {
                    return FrameCap::new_frame(
                        physical,
                        Mapping::NONE,
                        CapRights::ALL,
                        layout.cap_bits,
                        device,
                    )
                    .into_raw();
                },
            };
            CapAddress::new_cap_from_phys(kind, physical, 0, CapRights::ALL)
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
    use moa_sizes::Sizes;
    use moa_uapi::{
        BootMemoryKind, CapRights, ErrorCode, IpcBuffer, ObjectType, PhysAddr, PhysRange, UntypedOp,
    };

    use super::{
        CapabilityKind, CapabilitySlot, Invocation, InvocationError, ObjectLayout, RawCap, Refill,
        SchedulingContext, Tcb, UntypedRegion,
    };
    use crate::kernel::{CapAddress, KernelState};
    use crate::object::{FrameCap, Mapping, TcbSlot};

    #[repr(C, align(4096))]
    struct Page([u8; usize::SZ_4K]);

    #[test]
    fn untyped_properties_survive_cursor_updates_at_encoding_limits() {
        let max = 1 << ObjectType::MAX_SIZE_BITS;
        for memory in [BootMemoryKind::Private, BootMemoryKind::Shared, BootMemoryKind::Device] {
            let mut region = UntypedRegion::new(PhysRange::new(u64::SZ_8, u64::SZ_8 + max));
            // SAFETY: 描述符在能力使用期间存活，测试仅解码模拟物理范围。
            unsafe {
                let parent =
                    RawCap::initial_untyped(PhysAddr::from(&raw mut region as u64), memory);
                assert_eq!(parent.kind(), Some(CapabilityKind::Untyped));
                assert_eq!(parent.untyped_bounds(), (u64::SZ_8, max));
                assert_eq!(parent.untyped_shared_bit() != 0, memory == BootMemoryKind::Shared);
                assert_eq!(parent.untyped_is_device(), memory == BootMemoryKind::Device);
                for size in
                    [UntypedOp::MAX_EXACT_SIZE, UntypedOp::MAX_EXACT_SIZE.next_power_of_two(), max]
                {
                    let cap = parent.child_untyped(PhysAddr::from(u64::SZ_8), size);
                    let consumed = cap.with_untyped_cursor(size);
                    assert_eq!(consumed.kind(), Some(CapabilityKind::Untyped));
                    assert_eq!(consumed.untyped_bounds(), (u64::SZ_8, size));
                    assert_eq!(consumed.untyped_cursor(), size);
                    assert_eq!(consumed.with_untyped_cursor(0), cap);
                    assert_eq!(consumed.untyped_shared_bit(), parent.untyped_shared_bit());
                    assert_eq!(consumed.untyped_is_device(), parent.untyped_is_device());
                }
            }
        }
    }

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

    unsafe fn retype(
        kernel: &mut KernelState,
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
            let root =
                RawCap::new_cnode(PhysAddr::from(slots.as_mut_ptr() as u64), 0, CapRights::ALL, 3);
            let mut root_slot = CapabilitySlot::new(root);
            let ipc = ptr::from_mut(&mut buffer).cast::<IpcBuffer>();
            thread.slots[TcbSlot::IpcBuffer.value()] = CapabilitySlot::new(
                FrameCap::new_frame(
                    PhysAddr::from(ipc as u64),
                    Mapping::NONE,
                    CapRights::ALL,
                    12,
                    false,
                )
                .into_raw(),
            );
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
            kernel.invoke_untyped::<TestBoard, 0>(&invocation)?;
            assert_eq!(kernel.syscall.result_len, 1);
            Ok(kernel.syscall.result[0])
        }
    }

    #[test]
    fn child_untyped_preserves_exact_bounds_and_cursor() {
        let mut memory = Page([0xa5; usize::SZ_4K]);
        let base = memory.0.as_mut_ptr() as u64;
        let mut region = UntypedRegion::new(PhysRange::new(base, base + u64::SZ_4K));
        let mut slots = array::from_fn(|_| CapabilitySlot::new(RawCap::EMPTY));
        let mut children = array::from_fn(|_| CapabilitySlot::new(RawCap::EMPTY));
        let mut kernel = KernelState::test_storage();
        // SAFETY: 本测试独占后备页、区间描述符和两个存活的槽表。
        unsafe {
            let mut root = CapabilitySlot::new(RawCap::initial_untyped(
                PhysAddr::from(&raw mut region as u64),
                BootMemoryKind::Private,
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
            kernel.delete_slot::<TestBoard, 0>(ptr::null_mut(), &raw mut children[0]).unwrap();
            kernel.delete_slot::<TestBoard, 0>(ptr::null_mut(), &raw mut children[1]).unwrap();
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
        let mut slots = array::from_fn(|_| CapabilitySlot::new(RawCap::EMPTY));
        let mut kernel = KernelState::test_storage();
        kernel.sched.reschedule = true;
        // SAFETY: 本测试独占对齐的页、源能力和目标槽。
        unsafe {
            let physical = memory.0.as_mut_ptr() as u64;
            let cap = RawCap::new_untyped(physical, u64::SZ_4K, 12, false);
            let mut untyped = CapabilitySlot::new(cap);
            kernel.syscall.operation_steps = 99;
            assert!(
                retype(&mut kernel, &raw mut untyped, &mut slots, (ObjectType::Page4K, 0, 0), 0, 1)
                    .is_err()
            );
            assert!(kernel.syscall.preempted);
            assert_eq!(untyped.cap.data(), 0);
            assert_eq!(slots[0].cap, RawCap::EMPTY);
            assert!(memory.0.iter().all(|byte| *byte == 0));
            kernel.syscall.preempted = false;
            assert_eq!(
                retype(&mut kernel, &raw mut untyped, &mut slots, (ObjectType::Page4K, 0, 0), 0, 1),
                Ok(u64::SZ_4K)
            );
            assert_eq!(CapAddress::value(&slots[0].cap), physical);
        }
    }

    #[test]
    fn private_region_reports_padding_and_restarts_after_children_are_deleted() {
        let mut kernel = KernelState::test_storage();
        let mut pages: [Page; 3] = array::from_fn(|_| Page([0xa5; usize::SZ_4K]));
        let mut slots = array::from_fn(|_| CapabilitySlot::new(RawCap::EMPTY));
        let base = pages.as_mut_ptr() as u64;
        let mut region = UntypedRegion::new(PhysRange::new(base, base + 3 * u64::SZ_4K));
        let size = size_of::<Tcb>() as u64;
        // SAFETY: 连续三页属于同一区间，常驻描述符、源槽和目标槽均保活至测试结束。
        unsafe {
            let cap = RawCap::initial_untyped(
                PhysAddr::from(&raw mut region as u64),
                BootMemoryKind::Private,
            );
            let mut source = CapabilitySlot::new(cap);
            let src = &raw mut source;
            kernel.sched.reschedule = true;
            kernel.syscall.operation_steps = 99;
            assert!(retype(&mut kernel, src, &mut slots, (ObjectType::Tcb, 0, 0), 0, 2).is_err());
            assert!(kernel.syscall.preempted);
            assert_eq!(region.initialized, 2 * size);
            assert_eq!(source.cap.data(), 0);
            assert_eq!(slots[0].cap, RawCap::EMPTY);
            kernel.syscall.preempted = false;
            assert_eq!(
                retype(&mut kernel, src, &mut slots, (ObjectType::Tcb, 0, 0), 0, 2),
                Ok(2 * size)
            );
            assert_eq!(CapAddress::value(&slots[1].cap), base + size);
            assert_eq!(pages[0].0[2 * size_of::<Tcb>()], 0xa5);
            let before = source.cap;
            let failure = retype(&mut kernel, src, &mut slots, (ObjectType::Page4K, 0, 0), 2, 3);
            assert_eq!(
                failure,
                Err(InvocationError::argument(
                    ErrorCode::NotEnoughMemory,
                    3 * u64::SZ_4K - 2 * size
                ))
            );
            assert_eq!(source.cap, before);
            assert_eq!(slots[2].cap, RawCap::EMPTY);
            assert_eq!(
                retype(&mut kernel, src, &mut slots, (ObjectType::Page4K, 0, 0), 2, 2),
                Ok(3 * u64::SZ_4K)
            );
            assert_eq!(CapAddress::value(&slots[2].cap), base + u64::SZ_4K);
            assert!(pages[2].0.iter().all(|&byte| byte == 0));
            for slot in &mut slots[..4] {
                kernel.delete_slot::<TestBoard, 0>(ptr::null_mut(), slot).unwrap();
            }
            let mut copy = CapabilitySlot::new(RawCap::EMPTY);
            let derived = KernelState::derive_cap::<0>(src, &source.cap).unwrap();
            KernelState::insert_cap(src, &raw mut copy, derived);
            assert!(KernelState::has_children::<0>(src));
            assert_eq!(source.cap.data(), 3 * u64::SZ_4K);
            assert_eq!(
                retype(&mut kernel, &raw mut copy, &mut slots, (ObjectType::Tcb, 0, 0), 0, 1),
                Ok(size)
            );
            kernel.delete_slot::<TestBoard, 0>(ptr::null_mut(), &raw mut copy).unwrap();
            assert!(KernelState::has_children::<0>(src));
            kernel.delete_slot::<TestBoard, 0>(ptr::null_mut(), &raw mut slots[0]).unwrap();
            assert_eq!(
                retype(&mut kernel, src, &mut slots, (ObjectType::Tcb, 0, 0), 0, 1),
                Ok(size)
            );
        }
    }

    #[test]
    fn large_frames_align_the_physical_address_inside_a_device_region() {
        for (size, ty) in [(u64::SZ_2M, ObjectType::Page2M), (u64::SZ_1G, ObjectType::Page1G)] {
            let mut kernel = KernelState::test_storage();
            let mut region = UntypedRegion::new(PhysRange::new(size - u64::SZ_4K, 2 * size));
            let mut slots = array::from_fn(|_| CapabilitySlot::new(RawCap::EMPTY));
            // SAFETY: 设备页只发布物理地址；描述符和能力槽由测试独占。
            unsafe {
                let cap = RawCap::initial_untyped(
                    PhysAddr::from(&raw mut region as u64),
                    BootMemoryKind::Device,
                );
                let mut source = CapabilitySlot::new(cap);
                assert_eq!(
                    retype(&mut kernel, &raw mut source, &mut slots, (ty, 0, 0), 0, 1),
                    Ok(size + u64::SZ_4K)
                );
                assert_eq!(CapAddress::value(&slots[0].cap), size);
                assert_eq!(region.initialized, 0);
            }
        }
    }
}
