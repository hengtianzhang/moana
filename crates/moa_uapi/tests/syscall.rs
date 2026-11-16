//! 系统调用的公开编号、表示和未知值解码测试。

use core::mem::{align_of, size_of};

use moa_uapi::Syscall;

const ABI: [(Syscall, i64); 11] = [
    (Syscall::Send, -1),
    (Syscall::TrySend, -2),
    (Syscall::Recv, -3),
    (Syscall::TryRecv, -4),
    (Syscall::Call, -5),
    (Syscall::RecvCall, -6),
    (Syscall::TryRecvCall, -7),
    (Syscall::ReplyRecvCall, -8),
    (Syscall::TrySendRecvCall, -9),
    (Syscall::TrySendRecv, -10),
    (Syscall::YieldBudget, -11),
];

const _: () = {
    assert!(Syscall::Call.value() == -5);
    assert!(matches!(Syscall::try_from(-5), Some(Syscall::Call)));
    assert!(matches!(Syscall::from(-5), Syscall::Call));
    assert!(Syscall::try_from(i64::MIN).is_none());
};

#[test]
fn syscall_numbers_match_the_register_abi() {
    assert_eq!(Syscall::COUNT, ABI.len());
    for (index, (syscall, number)) in ABI.into_iter().enumerate() {
        assert_eq!(syscall.value(), number);
        assert_eq!(Syscall::try_from(number), Some(syscall));
        assert_eq!(Syscall::from(number), syscall);
        assert_eq!(Syscall::ALL[index], syscall);
        assert_eq!(!number, i64::try_from(index).expect("syscall index fits i64"));
    }
}

#[test]
fn unknown_numbers_do_not_alias_known_calls() {
    for raw in [
        i64::MIN,
        i64::MIN + 1,
        -0x1_0000_0001,
        -0x1_0000_000b,
        -257,
        -267,
        -12,
        0,
        1,
        63,
        255,
        0xffff_fff5,
        0xffff_ffff,
        i64::MAX,
    ] {
        assert_eq!(Syscall::try_from(raw), None, "unexpected syscall for {raw}");
    }
}

#[test]
fn syscall_representation_is_a_signed_64_bit_word() {
    assert_eq!(size_of::<Syscall>(), size_of::<i64>());
    assert_eq!(align_of::<Syscall>(), align_of::<i64>());
}
