//! 对象方法的固定编号、标志位和参数表示。

use core::mem::{align_of, size_of};

use moa_uapi::{
    AsidControlOp, AsidPoolOp, BreakpointAccess, BreakpointType, CapRights, CopyRegistersFlags,
    CpuState, DebugContextOp, DomainSetOp, FrameOp, IpiNumber, IrqControlOp, IrqHandlerOp,
    PageTableOp, PhysAddr, PowerManageOp, Priority, ReadRegistersFlags, SchedContextFlags,
    SchedContextOp, SchedControlOp, TcbFlags, TcbOp, TimeNs, VSpaceOp, VmAttributes,
    WriteRegistersFlags,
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
        SetSpace = 2,
        SetIpcBuffer = 3,
        SetPriority = 4,
        SetMcPriority = 5,
        SetSchedParams = 6,
        SetTimeoutEndpoint = 7,
        ReadRegisters = 8,
        WriteRegisters = 9,
        CopyRegisters = 10,
        Suspend = 11,
        Resume = 12,
        BindNotification = 13,
        UnbindNotification = 14,
        SetFlags = 15,
    ]);
}

#[test]
fn debug_method_numbers_are_fixed() {
    check_numbers!(DebugContextOp, [
        Bind = 1,
        Unbind = 2,
        SetBreakpoint = 3,
        GetBreakpoint = 4,
        UnsetBreakpoint = 5,
        ConfigureSingleStep = 6,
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
    check_numbers!(DomainSetOp, [Set = 1, ScheduleConfigure = 2, ScheduleSetStart = 3]);
}

#[test]
fn virtual_memory_method_numbers_are_fixed() {
    check_numbers!(AsidControlOp, [MakePool = 1]);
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
    check_numbers!(IrqControlOp, [Get = 1, IssueIpiSignal = 2]);
    check_numbers!(IrqHandlerOp, [SetNotification = 1, Ack = 2, Clear = 3]);
    check_numbers!(CpuState, [Online = 0, Off = 1, Starting = 2]);
    check_numbers!(PowerManageOp, [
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
        (PowerManageOp::CpuState, CapRights::READ),
        (PowerManageOp::SuspendLight, CapRights::WRITE),
        (PowerManageOp::Offline, CapRights::WRITE),
        (PowerManageOp::SuspendDeep, CapRights::GRANT),
        (PowerManageOp::Online, CapRights::GRANT),
        (PowerManageOp::SystemOff, CapRights::GRANT_REPLY),
        (PowerManageOp::SystemReset, CapRights::GRANT_REPLY),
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
    check_numbers!(BreakpointType, [
        Data = 0,
        Instruction = 1,
        SingleStep = 2,
        SoftwareBreakRequest = 3,
    ]);
    check_numbers!(BreakpointAccess, [Read = 0, Write = 1, ReadWrite = 2]);
}

#[test]
fn register_transfer_flags_select_the_documented_groups() {
    assert_eq!(ReadRegistersFlags::SUSPEND_SOURCE.value(), 1);
    assert_eq!(WriteRegistersFlags::RESUME_TARGET.value(), 1);
    assert_eq!(CopyRegistersFlags::SUSPEND_SOURCE.value(), 1);
    assert_eq!(CopyRegistersFlags::RESUME_TARGET.value(), 2);
    assert_eq!(CopyRegistersFlags::TRANSFER_FRAME.value(), 4);
    assert_eq!(CopyRegistersFlags::TRANSFER_INTEGER.value(), 8);
    assert_eq!(CopyRegistersFlags::all().value(), 15);
    assert_eq!(CopyRegistersFlags::try_from(16), None);
    assert_eq!(size_of::<CopyRegistersFlags>(), 8);
    assert_eq!(size_of::<ReadRegistersFlags>(), 8);
    assert_eq!(size_of::<WriteRegistersFlags>(), 8);
}

#[test]
fn scheduling_and_memory_flags_have_fixed_wire_bits() {
    assert_eq!(TcbFlags::FPU_DISABLED.value(), 1);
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
    assert_eq!(size_of::<TcbFlags>(), 8);
    assert_eq!(size_of::<SchedContextFlags>(), 8);
}

const ONE_NANOSECOND: TimeNs = TimeNs::from(1);
const SUB_MICROSECOND: TimeNs = TimeNs::from(999);

#[test]
fn time_priority_and_physical_address_preserve_full_message_words() {
    assert_eq!(ONE_NANOSECOND.value(), 1);
    assert_eq!(SUB_MICROSECOND.value(), 999);
    assert_eq!(TimeNs::from(u64::MAX).value(), u64::MAX);
    assert_eq!(Priority::MIN.value(), 0);
    assert_eq!(Priority::MAX.value(), 255);
    assert_eq!(Priority::from(256).value(), 256);
    assert_eq!(Priority::from(u64::MAX).value(), u64::MAX);
    assert_eq!(PhysAddr::from(u64::MAX).value(), u64::MAX);
    assert_eq!(size_of::<TimeNs>(), 8);
    assert_eq!(size_of::<Priority>(), 8);
    assert_eq!(size_of::<PhysAddr>(), 8);
    assert_eq!(align_of::<TimeNs>(), align_of::<u64>());
    assert_eq!(align_of::<Priority>(), align_of::<u64>());
    assert_eq!(align_of::<PhysAddr>(), align_of::<u64>());
}
