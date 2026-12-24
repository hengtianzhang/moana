// SPDX-License-Identifier: Apache-2.0
//! Monotonic allocation and object initialization in untyped context.

use core::mem::size_of;
use core::ptr;

use moa_sizes::Sizes;
use moa_uapi::{
    BootMemoryKind, CAP_ADDRESS_BITS, CapData, CapRights, ErrorCode, LookupError, ObjectType,
    PhysAddr, UntypedOp,
};

use super::{
    AsidPool, AsidPoolCap, CNodeCap, DebugContext, DebugContextCap, Endpoint, EndpointCap,
    FpContext, FpContextCap, FrameCap, IpiSignalCap, IrqHandlerCap, IrqState, Notification,
    NotificationCap, PageTableCap, PageTableMapping, PmuContext, PmuContextCap, Refill, Reply,
    ReplyCap, SchedContext, SchedContextCap, Tcb, TcbCap, VSpaceCap,
};
use crate::arch;
use crate::config::KernelConfig;
use crate::kernel::{
    Cap, CapabilityKind, CapabilitySlot, KernelState, Mapping, MdbNode, RawCap,
    resolve_slot_at_depth,
};
use crate::syscall::{Invocation, InvocationError, Result};

/// No physically allocated memory capability has been re-typed yet.
pub(crate) type UntypedCap = Cap<{ CapabilityKind::Untyped }>;

impl UntypedCap {
    // [6:5] is the memory type, [4] distinguishes the large block format.
    const MEMORY_MASK: u8 = 0x60;
    const SHARED: u8 = 1 << 5;
    const DEVICE: u8 = 1 << 6;
    const LARGE: u8 = 1 << 4;

    // The [3:0] bits of the large block format represent the exponent of the length relative to the
    // minimum large block size.
    const EXPONENT_MASK: u8 = Self::LARGE - 1;
    const EXPONENT_BASE: u32 = UntypedOp::MAX_EXACT_SIZE.ilog2() + 1;

    // The [3:2] and [1:0] fields store the length and cursor position in the two most significant
    // bits respectively.
    const SIZE_HIGH_SHIFT: u32 = 2;
    const CURSOR_HIGH_MASK: u8 = 0b11;
    const SIZE_HIGH_MASK: u8 = 0b11 << Self::SIZE_HIGH_SHIFT;
    const LOW_MASK: u64 = (1 << u32::BITS) - 1;

    /// # Safety
    ///
    /// The physical range must be valid, aligned to 8-byte boundaries, and the length must fall
    /// within the untyped encoding range.
    pub(crate) const unsafe fn new_untyped(
        base: PhysAddr,
        size: u64,
        memory: BootMemoryKind,
    ) -> Self {
        let memory = match memory {
            BootMemoryKind::Private => 0,
            BootMemoryKind::Shared => Self::SHARED,
            BootMemoryKind::Device => Self::DEVICE,
        };
        // SAFETY: The caller guarantees the physical address range, length, and
        // memory attributes are valid.
        unsafe { Self::encode_range(base, size, memory) }
    }

    const unsafe fn encode_range(base: PhysAddr, size: u64, memory: u8) -> Self {
        let (private, data) = if size <= UntypedOp::MAX_EXACT_SIZE {
            let units = size / u64::SZ_8;
            let high = (units >> u32::BITS).truncate::<u8>();
            (high << Self::SIZE_HIGH_SHIFT, (units & Self::LOW_MASK) << u32::BITS)
        } else {
            let exponent = (size.trailing_zeros() - Self::EXPONENT_BASE).truncate::<u8>();
            (Self::LARGE | exponent, 0)
        };
        // SAFETY: The caller guarantees the interval is encodable, the bitfield has
        // encoded length and memory type.
        unsafe { Self::new(CapRights::ALL, memory | private, base, data) }
    }

    const fn is_private(&self) -> bool {
        self.meta_private() & Self::MEMORY_MASK == 0
    }

    const fn is_device(&self) -> bool {
        self.meta_private() & Self::DEVICE != 0
    }

    /// Physical start and byte count of the untyped region.
    pub(crate) fn bounds(&self) -> (u64, u64) {
        let private = self.meta_private();
        let size = if private & Self::LARGE == 0 {
            let high = u64::from((private & Self::SIZE_HIGH_MASK) >> Self::SIZE_HIGH_SHIFT);
            let low = self.as_raw().data() >> u32::BITS;
            ((high << u32::BITS) | low) * u64::SZ_8
        } else {
            1 << (Self::EXPONENT_BASE + u32::from(private & Self::EXPONENT_MASK))
        };
        (self.as_raw().physical_address().value(), size)
    }

    fn cursor(&self) -> u64 {
        let private = self.meta_private();
        let data = self.as_raw().data();
        if private & Self::LARGE == 0 {
            let high = u64::from(private & Self::CURSOR_HIGH_MASK);
            ((high << u32::BITS) | (data & Self::LOW_MASK)) * u64::SZ_8
        } else {
            data
        }
    }

    /// Update the byte cursor relative to the physical origin.
    ///
    /// # Safety
    ///
    /// The cursor must be 8-byte aligned and not exceed the interval length.
    #[must_use]
    pub(crate) unsafe fn with_cursor(&self, cursor: u64) -> RawCap {
        let raw = self.as_raw();
        let private = self.meta_private();
        // SAFETY: Retain memory attributes, length, and base address. Cursor
        // is validated by the caller.
        unsafe {
            if private & Self::LARGE != 0 {
                return raw.with_data(cursor);
            }
            let units = cursor / u64::SZ_8;
            let high = (units >> u32::BITS).truncate::<u8>();
            let data = (raw.data() & !Self::LOW_MASK) | (units & Self::LOW_MASK);
            raw.with_private_data(Self::CURSOR_HIGH_MASK, high, data)
        }
    }
}

const _: () = {
    assert!(
        ObjectType::MAX_SIZE_BITS - UntypedCap::EXPONENT_BASE <= UntypedCap::EXPONENT_MASK as u32
    );
};

/// The reservation capability in the first destination slot keeps the initiating thread's
/// unfinished Retype operation alive.
#[derive(Debug)]
pub(crate) struct RetypeProgress {
    destination: *mut CapabilitySlot,
    source: *mut CapabilitySlot,
    size: u64,
    stride: u64,
    cleared: u64,
    count: u16,
    kind: u8,
}

impl RetypeProgress {
    pub(crate) const EMPTY: Self = Self {
        destination: ptr::null_mut(),
        source: ptr::null_mut(),
        size: 0,
        stride: 0,
        cleared: 0,
        count: 0,
        kind: 0,
    };

    /// # Safety
    ///
    /// The capability must be held by a live initiating thread. The slot must be a reserved new
    /// location or null.
    #[inline(always)]
    pub(crate) unsafe fn update_slot(cap: &RawCap, slot: *mut CapabilitySlot) {
        if cap.is_kind(CapabilityKind::RetypeReservation) {
            let owner = cap.data() as *mut Tcb;
            // SAFETY: Released before the initiating thread is destroyed, with only this core
            // updating the record.
            unsafe { (*owner).retype.destination = slot };
        }
    }
}

const _: () = {
    assert!(UntypedOp::MAX_OBJECTS <= u16::MAX as u64);
    let mut index = 0;
    while index < ObjectType::COUNT {
        assert!(ObjectType::ALL[index].value() <= u8::MAX as u64);
        index += 1;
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

    const fn needs_clear(ty: ObjectType) -> bool {
        !matches!(
            ty,
            ObjectType::Untyped | ObjectType::Page4K | ObjectType::Page2M | ObjectType::Page1G
        )
    }

    fn new(
        ty: ObjectType,
        object_arg: u64,
        hardware_slots: usize,
        sgi_groups: usize,
    ) -> Result<Self> {
        if !matches!(ty, ObjectType::Untyped | ObjectType::SchedContext | ObjectType::PmuContext)
            && object_arg >= 64
        {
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
                let bytes = sgi_groups as u64 * u64::SZ_8;
                let size = bytes.max(1 << ObjectType::MIN_SIZE_BITS);
                return Ok(Self { size, ..Self::fixed::<u64>() });
            },
            ObjectType::DebugContext => {
                if hardware_slots == 0 {
                    return Err(InvocationError::new(ErrorCode::IllegalOperation));
                }
                return Ok(Self {
                    size: DebugContext::bytes(hardware_slots) as u64,
                    ..Self::fixed::<DebugContext>()
                });
            },
            ObjectType::PmuContext => {
                if hardware_slots == 0 {
                    return Err(InvocationError::new(ErrorCode::IllegalOperation));
                }
                let max = hardware_slots as u64;
                if !(1..=max).contains(&object_arg) {
                    return Err(InvocationError::range(1, max));
                }
                return Ok(Self {
                    size: PmuContext::bytes(arch::word_to_usize(object_arg)) as u64,
                    ..Self::fixed::<PmuContext>()
                });
            },
            ObjectType::SchedContext => {
                let layout = Self::fixed::<SchedContext>();
                let refill_bytes = size_of::<Refill>() as u64;
                let max = ((1 << ObjectType::MAX_SIZE_BITS) - layout.size) / refill_bytes;
                if !(SchedContext::MIN_REFILLS..=max).contains(&object_arg) {
                    return Err(InvocationError::range(SchedContext::MIN_REFILLS, max));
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

struct RetypeObjects {
    destination: *mut CapabilitySlot,
    layout: ObjectLayout,
    kind: ObjectType,
    stride: u64,
    count: u64,
}

impl KernelState {
    pub(crate) unsafe fn invoke_untyped<C: KernelConfig>(
        &mut self,
        invocation: &Invocation,
    ) -> Result<()> {
        // SAFETY: Dispatch validated request. On preemption exit, retain reservation. On normal
        // error, end operation.
        unsafe {
            let result = self.retype::<C>(invocation);
            if result.is_err() && !self.syscall.preempted {
                Self::cancel_retype(invocation.thread);
            }
            result
        }
    }

    unsafe fn retype<C: KernelConfig>(&mut self, invocation: &Invocation) -> Result<()> {
        // SAFETY: The call describes a validated target and accompanying capability. All memory is
        // exclusively held by Untyped.
        unsafe {
            if invocation.label != UntypedOp::Retype.value() {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            invocation.require(7, 1)?;
            let ty = ObjectType::try_from(invocation.word(0))
                .ok_or_else(|| InvocationError::argument(ErrorCode::InvalidArgument, 0))?;
            let hardware_slots = match ty {
                ObjectType::DebugContext => self.context.debug.slot_counts.slot_count(),
                ObjectType::PmuContext if C::CPU_CAP.has_pmuv3 => {
                    usize::from(self.context.pmu.event_counters) + 1
                },
                _ => 0,
            };
            let mut layout =
                ObjectLayout::new(ty, invocation.word(1), hardware_slots, self.irq.sgi_groups)?;
            let alignment = invocation.word(6);
            if alignment > 1 << ObjectType::MAX_SIZE_BITS {
                return Err(InvocationError::range(0, 1 << ObjectType::MAX_SIZE_BITS));
            }
            if alignment != 0 && !alignment.is_power_of_two() {
                return Err(InvocationError::argument(ErrorCode::InvalidArgument, 6));
            }
            // Derivation may update the source slot. Batches of objects use the parent capability
            // at the time of entry.
            let raw = (*invocation.slot).cap;
            let cap = UntypedCap::unchecked_from(&raw);
            let private = cap.is_private();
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
            let (destination, count) = Self::retype_slots::<C>(invocation)?;
            layout.align = layout.align.max(alignment);
            let stride = moa_align::align_up(layout.size, layout.align);
            let objects = RetypeObjects { destination, layout, kind: ty, stride, count };
            self.retype_objects::<C>(invocation, cap, &objects)
        }
    }

    unsafe fn retype_slots<C: KernelConfig>(
        invocation: &Invocation,
    ) -> Result<(*mut CapabilitySlot, u64)> {
        // SAFETY: Caller has confirmed message length and presence of attached capability.
        unsafe {
            let depth = invocation.word(3);
            if depth > CAP_ADDRESS_BITS {
                return Err(InvocationError::range(0, CAP_ADDRESS_BITS));
            }
            let mut root = invocation.cap(0);
            if depth != 0 {
                let index = invocation.word(2);
                root = &(*resolve_slot_at_depth::<C>(root, index, depth, true, false)?).cap;
            }
            let Some(root) = CNodeCap::checked_from(root) else {
                return Err(InvocationError::Lookup {
                    source: false,
                    reason: LookupError::InvalidRoot,
                });
            };
            let offset = invocation.word(4);
            let count = invocation.word(5);
            let slots = 1u64 << root.radix();
            if offset >= slots {
                return Err(InvocationError::range(0, slots - 1));
            }
            if !(1..=UntypedOp::MAX_OBJECTS).contains(&count) {
                return Err(InvocationError::range(1, UntypedOp::MAX_OBJECTS));
            }
            if count > slots - offset {
                return Err(InvocationError::range(1, slots - offset));
            }
            arch::speculation_barrier();
            Ok((root.slots::<C>().add(arch::word_to_usize(offset)), count))
        }
    }

    unsafe fn retype_objects<C: KernelConfig>(
        &mut self,
        invocation: &Invocation,
        cap: &UntypedCap,
        objects: &RetypeObjects,
    ) -> Result<()> {
        let RetypeObjects { destination, layout, kind, stride, count } = objects;
        let (base, total) = cap.bounds();
        let bytes = (count - 1) * stride + layout.size;
        let thread = invocation.thread;
        let source = invocation.slot;
        // SAFETY: Source, destination slot ranges, and thread have been validated. Before clearing,
        // verify empty slots and physical ranges.
        unsafe {
            let progress = &(*thread).retype;
            let reserved = progress.destination;
            let resumed = if reserved.is_null() {
                false
            } else {
                let matches = reserved == *destination
                    && progress.source == source
                    && u64::from(progress.kind) == kind.value()
                    && progress.size == layout.size
                    && progress.stride == *stride
                    && u64::from(progress.count) == *count;
                if !matches {
                    Self::cancel_retype(thread);
                }
                matches
            };
            for index in u64::from(resumed)..*count {
                let slot = destination.add(arch::word_to_usize(index));
                if !(*slot).cap.is_empty() {
                    return Err(InvocationError::new(ErrorCode::DeleteFirst));
                }
            }
            let (start, mut cleared) = if resumed {
                let physical = (**destination).cap.physical_address().value();
                if physical < base || !moa_align::is_aligned(physical, layout.align) {
                    return Err(InvocationError::new(ErrorCode::IllegalOperation));
                }
                let start = physical - base;
                let cursor = cap.cursor();
                if start > cursor || bytes > cursor - start {
                    return Err(InvocationError::new(ErrorCode::IllegalOperation));
                }
                (start, progress.cleared)
            } else {
                let cursor =
                    if Self::has_untyped_children(source, base, total) { cap.cursor() } else { 0 };
                let start = moa_align::align_up(base + cursor, layout.align) - base;
                if start > total || bytes > total - start {
                    return Err(InvocationError::argument(
                        ErrorCode::NotEnoughMemory,
                        total - cursor,
                    ));
                }
                (start, 0)
            };
            arch::speculation_barrier();
            let next = start + bytes;
            let physical = base + start;
            let clear = if !ObjectLayout::needs_clear(*kind) {
                Ok(())
            } else if *count == 1 && layout.size <= u64::SZ_4K {
                let address = arch::phys_to_virt_ptr::<C, u8>(PhysAddr::from(physical));
                address.write_bytes(0, arch::word_to_usize(layout.size));
                Ok(())
            } else {
                self.clear_retype::<C>(thread, physical, objects, &mut cleared)
            };
            if let Err(error) = clear {
                if resumed {
                    (*thread).retype.cleared = cleared;
                } else {
                    let marker = RawCap::new_with_phys_data(
                        CapabilityKind::RetypeReservation,
                        PhysAddr::from(physical),
                        thread as u64,
                    );
                    Self::insert_cap(source, *destination, marker);
                    (*source).cap = cap.with_cursor(next);
                    (*thread).retype = RetypeProgress {
                        destination: *destination,
                        source,
                        size: layout.size,
                        stride: *stride,
                        cleared,
                        count: count.truncate(),
                        kind: kind.value().truncate(),
                    };
                }
                return Err(error);
            }
            if resumed {
                Self::empty_slot(*destination);
            }
            Self::insert_retyped_objects::<C>(source, physical, objects, cap);
            if !resumed {
                (*source).cap = cap.with_cursor(next);
            }
            self.syscall.set_word_reply(next);
            Ok(())
        }
    }

    unsafe fn insert_retyped_objects<C: KernelConfig>(
        source: *mut CapabilitySlot,
        physical: u64,
        objects: &RetypeObjects,
        parent: &UntypedCap,
    ) {
        let RetypeObjects { destination, layout, kind, stride, count } = objects;
        // SAFETY: The destination slots are contiguous and empty. Any backing memory that requires
        // zeroing has been cleared.
        unsafe {
            // Maintain insertion order during slot insertion: source slot, highest target slot,
            // remaining target slots, original successor.
            let last = destination.add(arch::word_to_usize(count - 1));
            let successor = (*source).mdb.next();
            let mut previous = source;
            let mut slot = last;
            for index in (1..*count).rev() {
                let next = slot.sub(1);
                let cap =
                    Self::create_object::<C>(*kind, physical + index * stride, layout, parent);
                slot.write(CapabilitySlot { cap, mdb: MdbNode::new(previous, next, true) });
                previous = slot;
                slot = next;
            }
            let cap = Self::create_object::<C>(*kind, physical, layout, parent);
            slot.write(CapabilitySlot { cap, mdb: MdbNode::new(previous, successor, true) });
            (*source).mdb.set_next(last);
            if !successor.is_null() {
                (*successor).mdb.set_prev(*destination);
            }
        }
    }

    /// # Safety
    ///
    /// Thread must be alive and exclusively owned by this core.
    #[inline]
    pub(super) unsafe fn cancel_retype(thread: *mut Tcb) {
        // SAFETY: When a reserved slot is deleted, thread records are cleared synchronously, so a
        // non-empty slot pointer remains valid.
        unsafe {
            let destination = (*thread).retype.destination;
            if !destination.is_null() {
                Self::empty_slot(destination);
            }
        }
    }

    unsafe fn clear_retype<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        start: u64,
        objects: &RetypeObjects,
        progress: &mut u64,
    ) -> Result<()> {
        let size = objects.layout.size;
        let stride = objects.stride;
        let count = objects.count;
        let (size, count) = if size == stride { (size * count, 1) } else { (size, count) };
        // SAFETY: The request is valid. The reservation protects the range across preemption while
        // the kernel clears it.
        unsafe {
            let cleared = *progress;
            let (mut index, mut offset) = if count == 1 || cleared == 0 {
                (0, cleared)
            } else {
                (cleared / size, cleared % size)
            };
            while index < count {
                let base = arch::phys_to_virt_ptr::<C, u8>(PhysAddr::from(start + index * stride));
                while offset < size {
                    let chunk = (size - offset).min(u64::SZ_4K);
                    ptr::write_bytes(
                        base.add(arch::word_to_usize(offset)),
                        0,
                        arch::word_to_usize(chunk),
                    );
                    offset += chunk;
                    if let Err(error) = self.preemption_point::<C>(current) {
                        // Progress counts only the bytes actually cleared to zero,
                        // skipping alignment holes.
                        *progress = index * size + offset;
                        return Err(error);
                    }
                }
                offset = 0;
                index += 1;
            }
            Ok(())
        }
    }

    const unsafe fn create_object<C: KernelConfig>(
        ty: ObjectType,
        physical: u64,
        layout: &ObjectLayout,
        parent: &UntypedCap,
    ) -> RawCap {
        // SAFETY: The range is aligned and passed memory type validation. Private ranges requiring
        // zeroing have been zeroed.
        unsafe {
            let physical = PhysAddr::from(physical);
            let device = parent.is_device();
            match ty {
                ObjectType::Untyped => {
                    let memory = parent.meta_private() & UntypedCap::MEMORY_MASK;
                    UntypedCap::encode_range(physical, layout.size, memory).into_raw()
                },
                ObjectType::Tcb => TcbCap::retype::<C>(physical).into_raw(),
                ObjectType::Endpoint => {
                    EndpointCap::new_with_rights_phys(CapRights::ALL, physical).into_raw()
                },
                ObjectType::Notification => {
                    NotificationCap::new_with_rights_phys(CapRights::ALL, physical).into_raw()
                },
                ObjectType::Reply => {
                    ReplyCap::new_with_rights_phys(CapRights::ALL, physical).into_raw()
                },
                ObjectType::SchedContext => {
                    let capacity = (arch::word_to_usize(layout.size) - size_of::<SchedContext>())
                        / size_of::<Refill>();
                    SchedContext::init_zeroed(arch::phys_to_virt_ptr::<C, _>(physical), capacity);
                    SchedContextCap::new_sched_context(physical, capacity as u64).into_raw()
                },
                ObjectType::DebugContext => {
                    DebugContext::init(
                        arch::phys_to_virt_ptr::<C, _>(physical),
                        arch::word_to_usize(layout.size),
                    );
                    DebugContextCap::new_with_rights_phys(CapRights::ALL, physical).into_raw()
                },
                ObjectType::PmuContext => {
                    PmuContext::init(
                        arch::phys_to_virt_ptr::<C, _>(physical),
                        arch::word_to_usize(layout.size),
                    );
                    let rights = CapRights::READ.union(CapRights::WRITE);
                    PmuContextCap::new_with_rights_phys(rights, physical).into_raw()
                },
                ObjectType::FpContext => {
                    FpContextCap::new_with_rights_phys(CapRights::ALL, physical).into_raw()
                },
                ObjectType::IrqHandler => IrqHandlerCap::new_unconfigured(physical).into_raw(),
                ObjectType::IpiSignal => IpiSignalCap::new_unconfigured(physical).into_raw(),
                ObjectType::AsidPool => AsidPoolCap::new_unregistered(physical).into_raw(),
                ObjectType::CNode => {
                    CNodeCap::new_cnode(physical, CapData::from(0), CapRights::ALL, layout.cap_bits)
                        .into_raw()
                },
                ObjectType::VSpace => VSpaceCap::new_vspace(physical, 0).into_raw(),
                ObjectType::PageTable => {
                    PageTableCap::new_page_table(physical, PageTableMapping::NONE).into_raw()
                },
                ObjectType::Page4K | ObjectType::Page2M | ObjectType::Page1G => {
                    FrameCap::new_frame(
                        physical,
                        Mapping::NONE,
                        CapRights::ALL,
                        layout.cap_bits,
                        device,
                    )
                    .into_raw()
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use moa_sizes::Sizes;
    use moa_uapi::{BootMemoryKind, ErrorCode, ObjectType, PhysAddr, UntypedOp};

    use super::{InvocationError, ObjectLayout, PmuContext, Refill, SchedContext, UntypedCap};

    #[test]
    fn exact_and_large_untyped_store_the_range_start() {
        let base = PhysAddr::from(0x1008);
        for size in [
            16,
            24,
            u64::SZ_32G + u64::SZ_8G,
            UntypedOp::MAX_EXACT_SIZE,
            u64::SZ_128G,
            1 << ObjectType::MAX_SIZE_BITS,
        ] {
            // SAFETY: Only validate encoding, without dereferencing and testing physical addresses.
            unsafe {
                let cap = UntypedCap::new_untyped(base, size, BootMemoryKind::Shared);
                assert_eq!(cap.cursor(), 0);
                let mut raw = cap.into_raw();
                for cursor in [size, (u64::SZ_32G + u64::SZ_8).min(size), 0] {
                    raw = UntypedCap::unchecked_from(&raw).with_cursor(cursor);
                    let cap = UntypedCap::unchecked_from(&raw);
                    assert_eq!(cap.bounds(), (base.value(), size));
                    assert_eq!(cap.cursor(), cursor);
                    assert!(!cap.is_private() && !cap.is_device());
                    assert_eq!(
                        cap.meta_private() & UntypedCap::LARGE != 0,
                        size > UntypedOp::MAX_EXACT_SIZE,
                    );
                }
            }
        }
    }

    #[test]
    fn exact_untyped_retype_checks_the_new_limit() {
        for size in [u64::SZ_32G + u64::SZ_8, UntypedOp::MAX_EXACT_SIZE, u64::SZ_128G] {
            let layout = ObjectLayout::new(ObjectType::Untyped, size, 0, 0).unwrap();
            assert_eq!((layout.size, layout.align), (size, u64::SZ_8));
        }
        let invalid = ObjectLayout::new(ObjectType::Untyped, u64::SZ_128G + u64::SZ_8, 0, 0);
        assert!(invalid.is_err());
    }

    #[test]
    fn ipi_signal_layout_reserves_an_operand_per_group() {
        for (groups, bytes) in [(1, 16), (2, 16), (3, 24), (4, 32)] {
            let layout = ObjectLayout::new(ObjectType::IpiSignal, 0, 0, groups).unwrap();
            assert_eq!(layout.size, bytes);
            assert_eq!(layout.align, u64::SZ_8);
        }
    }

    #[test]
    fn sched_context_layout_uses_exact_refill_count() {
        let header = size_of::<SchedContext>() as u64;
        let refill = size_of::<Refill>() as u64;
        let max = ((1 << ObjectType::MAX_SIZE_BITS) - header) / refill;
        for count in [2, 3, 65, max] {
            let layout = ObjectLayout::new(ObjectType::SchedContext, count, 0, 1).unwrap();
            assert_eq!(layout.size, header + count * refill);
            assert_eq!(layout.align, align_of::<SchedContext>() as u64);
        }
        for count in [0, 1, max + 1, u64::MAX] {
            assert_eq!(
                ObjectLayout::new(ObjectType::SchedContext, count, 0, 1).err(),
                Some(InvocationError::range(2, max)),
            );
        }
    }

    #[test]
    fn pmu_context_layout_uses_the_requested_event_capacity() {
        let max = 7;
        for capacity in [1, 3, max] {
            let layout =
                ObjectLayout::new(ObjectType::PmuContext, capacity as u64, max, 1).unwrap();
            assert_eq!(layout.size, PmuContext::bytes(capacity) as u64);
            assert_eq!(layout.align, align_of::<PmuContext>() as u64);
        }
        for capacity in [0, max as u64 + 1, u64::MAX] {
            assert_eq!(
                ObjectLayout::new(ObjectType::PmuContext, capacity, max, 1).err(),
                Some(InvocationError::range(1, max as u64)),
            );
        }
        assert_eq!(
            ObjectLayout::new(ObjectType::PmuContext, 1, 0, 1).err(),
            Some(InvocationError::new(ErrorCode::IllegalOperation)),
        );
    }
}
