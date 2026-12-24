//! Fixed number, flags, and parameter representation for object method calls.

use core::mem::{align_of, size_of};

use moa_uapi::{
    AsidControlOp, AsidPoolOp, BreakpointAccess, BreakpointType, CapRights, CopyRegistersFlags,
    CpuState, DebugContextOp, DomainControlOp, FpContextOp, FrameOp, IpiNumber, IrqControlOp,
    IrqHandlerOp, PageTableOp, PhysAddr, PmuContextOp, PmuControlOp, PmuEvent, PowerControlOp,
    Priority, ReadRegistersFlags, SchedContextFlags, SchedContextOp, SchedControlOp, TcbOp,
    VSpaceOp, VmAttributes, WriteRegistersFlags,
};

macro_rules! check_numbers {
    ($ty:ident, [$($variant:ident = $value:literal),+ $(,)?]) => {
        let expected = [$(( $ty::$variant, $value )),+];
        assert_eq!($ty::ALL.len(), expected.len());
        assert_eq!(size_of::<$ty>(), 8);
        assert_eq!(align_of::<$ty>(), align_of::<u64>());
        for (variant, value) in expected {
            assert_eq!(variant.value(), value);
            assert_eq!($ty::try_from(value), Some(variant));
        }
        assert_eq!($ty::try_from(u64::MAX), None);
        assert_eq!($ty::try_from(1 << 32), None);
    };
}

#[test]
fn tcb_method_numbers_are_fixed() {
    check_numbers!(TcbOp, [
        Configure = 1,
        SetCNode = 2,
        SetVSpace = 3,
        SetIpcBuffer = 4,
        SetPriority = 5,
        SetMcPriority = 6,
        SetFaultEndpoint = 7,
        SetTimeoutEndpoint = 8,
        SetDebugEndpoint = 9,
        ReadRegisters = 10,
        WriteRegisters = 11,
        CopyRegisters = 12,
        Suspend = 13,
        Resume = 14,
        BindNotification = 15,
        UnbindNotification = 16,
    ]);
}

#[test]
fn fp_context_method_numbers_are_fixed() {
    check_numbers!(FpContextOp, [Bind = 1, Unbind = 2, ReadRegisters = 3, WriteRegisters = 4]);
}

#[test]
fn debug_method_numbers_are_fixed() {
    check_numbers!(DebugContextOp, [
        Bind = 1,
        Unbind = 2,
        SetBreakpoint = 3,
        GetBreakpoint = 4,
        UnsetBreakpoint = 5,
    ]);
}

#[test]
fn scheduler_method_numbers_are_fixed() {
    check_numbers!(SchedControlOp, [Configure = 1]);
    check_numbers!(SchedContextOp, [
        Bind = 1,
        Unbind = 2,
        UnbindObject = 3,
        Consumed = 4,
        YieldTo = 5,
    ]);
    check_numbers!(DomainControlOp, [Set = 1, ScheduleConfigure = 2, ScheduleSetStart = 3]);
}

#[test]
fn virtual_memory_method_numbers_are_fixed() {
    check_numbers!(AsidControlOp, [ConfigurePool = 1]);
    check_numbers!(AsidPoolOp, [Assign = 1]);
    check_numbers!(PageTableOp, [Map = 1, Unmap = 2]);
    check_numbers!(VSpaceOp, [
        CleanData = 1,
        InvalidateData = 2,
        CleanInvalidateData = 3,
        UnifyInstruction = 4,
    ]);
    check_numbers!(FrameOp, [
        Map = 1,
        Unmap = 2,
        GetAddress = 3,
        CleanData = 4,
        InvalidateData = 5,
        CleanInvalidateData = 6,
        UnifyInstruction = 7,
    ]);
    assert_eq!(AsidControlOp::POOL_SIZE, 4096);
}

#[test]
fn interrupt_and_power_method_numbers_are_fixed() {
    check_numbers!(IrqControlOp, [ConfigureHandler = 1, ConfigureIpiSignal = 2]);
    check_numbers!(IrqHandlerOp, [SetNotification = 1, Ack = 2, Clear = 3]);
    check_numbers!(CpuState, [Online = 0, Off = 1, Starting = 2]);
    check_numbers!(PowerControlOp, [
        SuspendLight = 1,
        SuspendDeep = 2,
        Offline = 3,
        CpuState = 4,
        Online = 5,
        SystemOff = 6,
        SystemReset = 7
    ]);
}

#[test]
fn power_methods_require_one_of_four_independent_rights() {
    for (op, right) in [
        (PowerControlOp::CpuState, CapRights::READ),
        (PowerControlOp::SuspendLight, CapRights::WRITE),
        (PowerControlOp::Offline, CapRights::WRITE),
        (PowerControlOp::SuspendDeep, CapRights::GRANT),
        (PowerControlOp::Online, CapRights::GRANT),
        (PowerControlOp::SystemOff, CapRights::GRANT_REPLY),
        (PowerControlOp::SystemReset, CapRights::GRANT_REPLY),
    ] {
        assert_eq!(op.required_right(), right);
    }
}

#[test]
fn ipi_numbers_accept_only_gic_sgis() {
    for raw in 0..=15 {
        assert_eq!(IpiNumber::try_from(raw).unwrap().value(), raw);
    }
    for raw in [16, 1 << 32, u64::MAX] {
        assert_eq!(IpiNumber::try_from(raw), None);
    }
}

#[test]
fn breakpoint_parameter_numbers_are_fixed() {
    check_numbers!(BreakpointType, [Data = 0, Instruction = 1, SingleStep = 2,]);
    check_numbers!(BreakpointAccess, [Read = 0, Write = 1, ReadWrite = 2]);
}

#[test]
fn register_transfer_flags_have_fixed_wire_bits() {
    assert_eq!(ReadRegistersFlags::SUSPEND_SOURCE.value(), 1);
    assert_eq!(WriteRegistersFlags::RESUME_TARGET.value(), 1);
    assert_eq!(CopyRegistersFlags::SUSPEND_SOURCE.value(), 1);
    assert_eq!(CopyRegistersFlags::RESUME_TARGET.value(), 2);
    assert_eq!(CopyRegistersFlags::all().value(), 3);
    assert_eq!(CopyRegistersFlags::try_from(4), None);
    assert_eq!(size_of::<CopyRegistersFlags>(), 8);
    assert_eq!(size_of::<ReadRegistersFlags>(), 8);
    assert_eq!(size_of::<WriteRegistersFlags>(), 8);
}

#[test]
fn scheduling_and_memory_flags_have_fixed_wire_bits() {
    assert_eq!(SchedContextFlags::SPORADIC.value(), 1);
    assert_eq!(VmAttributes::NOCACHE.value(), 1);
    assert_eq!(VmAttributes::DEVICE.value(), 2);
    assert_eq!(VmAttributes::UXN.value(), 4);
    assert_eq!(VmAttributes::DEFAULT.value(), 0);
    assert_eq!(VmAttributes::all().value(), 7);
    let attributes = VmAttributes::NOCACHE | VmAttributes::UXN;
    assert_eq!(attributes.value(), 5);
    assert!(!attributes.contains(VmAttributes::DEVICE));
    let device = VmAttributes::DEVICE | VmAttributes::UXN;
    assert_eq!(device.value(), 6);
    assert!(!device.contains(VmAttributes::NOCACHE));
    assert_eq!(VmAttributes::try_from(8), None);
    assert_eq!(VmAttributes::from(8).value(), 8);
    assert_eq!(size_of::<VmAttributes>(), 8);
    assert_eq!(size_of::<SchedContextFlags>(), 8);
}

#[test]
fn priority_and_physical_address_preserve_full_message_words() {
    assert_eq!(Priority::MIN.value(), 0);
    assert_eq!(Priority::MAX.value(), 255);
    assert_eq!(Priority::from(256).value(), 256);
    assert_eq!(Priority::from(u64::MAX).value(), u64::MAX);
    assert_eq!(PhysAddr::from(u64::MAX).value(), u64::MAX);
    assert_eq!(size_of::<Priority>(), 8);
    assert_eq!(size_of::<PhysAddr>(), 8);
    assert_eq!(align_of::<Priority>(), align_of::<u64>());
    assert_eq!(align_of::<PhysAddr>(), align_of::<u64>());
}

#[test]
fn pmu_event_codes_round_trip_and_method_numbers_are_fixed() {
    let expected = [
        (PmuEvent::L1I_CACHE_REFILL, 0x0001),
        (PmuEvent::L1D_CACHE_REFILL, 0x0003),
        (PmuEvent::INST_RETIRED, 0x0008),
        (PmuEvent::BR_MIS_PRED, 0x0010),
        (PmuEvent::CPU_CYCLES, 0x0011),
        (PmuEvent::BR_RETIRED, 0x0021),
        (PmuEvent::LL_CACHE_MISS, 0x0033),
        (PmuEvent::DTLB_WALK, 0x0034),
        (PmuEvent::STALL_SLOT, 0x003f),
        (PmuEvent::SAMPLE_POP, 0x4000),
        (PmuEvent::MEM_ACCESS_CHECKED_WR, 0x4026),
    ];
    assert_eq!(size_of::<PmuEvent>(), size_of::<u16>());
    for (event, number) in expected {
        assert_eq!(event.value(), number);
        assert_eq!(PmuEvent::from(number), event);
    }
    for number in [0x00c0, 0x8000, u16::MAX] {
        assert_eq!(PmuEvent::from(number).value(), number);
    }
    check_numbers!(PmuControlOp, [Configure = 1]);
    check_numbers!(PmuContextOp, [Start = 1, Stop = 2, Read = 3]);
}

#[test]
fn pmu_event_bitmap_distinguishes_unreported_and_unqueryable_events() {
    let events = [(1 << 0x08) | (1 << 0x3f), (1 << 0) | (1 << 63)];
    for event in
        [PmuEvent::INST_RETIRED, PmuEvent::STALL_SLOT, PmuEvent::SAMPLE_POP, PmuEvent::from(0x403f)]
    {
        assert_eq!(event.bitmap_support(&events), Some(true));
    }
    for event in [PmuEvent::SW_INCR, PmuEvent::CHAIN, PmuEvent::BR_RETIRED, PmuEvent::SAMPLE_FEED] {
        assert_eq!(event.bitmap_support(&events), Some(false));
    }
    for number in [0x0040, 0x00c0, 0x03ff, 0x0400, 0x4040, u16::MAX] {
        assert_eq!(PmuEvent::from(number).bitmap_support(&events), None);
    }
}
