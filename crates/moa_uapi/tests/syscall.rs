//! Test for public syscall numbers, their representation, and decoding of unknown values.

use core::mem::{align_of, size_of};

use moa_uapi::Syscall;

const ABI: [(Syscall, u64); 11] = [
    (Syscall::Send, 0),
    (Syscall::TrySend, 1),
    (Syscall::Recv, 2),
    (Syscall::TryRecv, 3),
    (Syscall::Call, 4),
    (Syscall::RecvCall, 5),
    (Syscall::TryRecvCall, 6),
    (Syscall::ReplyRecvCall, 7),
    (Syscall::TrySendRecvCall, 8),
    (Syscall::TrySendRecv, 9),
    (Syscall::YieldBudget, 10),
];

const _: () = {
    assert!(Syscall::Call.value() == 4);
    assert!(matches!(Syscall::try_from(4), Some(Syscall::Call)));
    assert!(matches!(Syscall::from(4), Syscall::Call));
    assert!(Syscall::try_from(u64::MAX).is_none());
};

#[test]
fn syscall_numbers_match_the_register_abi() {
    assert_eq!(Syscall::COUNT, ABI.len());
    for (index, (syscall, number)) in ABI.into_iter().enumerate() {
        assert_eq!(syscall.value(), number);
        assert_eq!(Syscall::try_from(number), Some(syscall));
        assert_eq!(Syscall::from(number), syscall);
        assert_eq!(Syscall::ALL[index], syscall);
        assert_eq!(number, u64::try_from(index).expect("syscall index fits u64"));
    }
}

#[test]
fn unknown_numbers_do_not_alias_known_calls() {
    for raw in [11, 63, 0x100, 0x10a, 0x1_0000_0000, 0x1_0000_000a, 1 << 63, u64::MAX] {
        assert_eq!(Syscall::try_from(raw), None, "unexpected syscall for {raw}");
    }
}

#[test]
fn syscall_representation_is_an_unsigned_64_bit_word() {
    assert_eq!(size_of::<Syscall>(), size_of::<u64>());
    assert_eq!(align_of::<Syscall>(), align_of::<u64>());
}
