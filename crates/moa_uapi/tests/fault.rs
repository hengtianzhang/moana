//! 通过公开接口核对故障类型和消息字布局。

use moa_time::TimeNs;
use moa_uapi::{BreakpointType, Fault, FaultDecodeError, FaultLabel, LookupError, MessageInfo};

#[test]
fn fault_wire_words_round_trip() {
    for (fault, label, expected) in [
        (
            Fault::Capability {
                pc: 1,
                address: 2,
                receive: false,
                reason: LookupError::InvalidRoot,
            },
            FaultLabel::Capability,
            &[1, 2, 0, 1][..],
        ),
        (
            Fault::Capability {
                pc: 1,
                address: 2,
                receive: true,
                reason: LookupError::MissingCapability { bits_left: 63 },
            },
            FaultLabel::Capability,
            &[1, 2, 1, 2, 63][..],
        ),
        (
            Fault::Capability {
                pc: 1,
                address: 2,
                receive: true,
                reason: LookupError::DepthMismatch { bits_left: 63, required_bits: 64 },
            },
            FaultLabel::Capability,
            &[1, 2, 1, 3, 63, 64][..],
        ),
        (
            Fault::Capability {
                pc: 1,
                address: 2,
                receive: true,
                reason: LookupError::GuardMismatch {
                    bits_left: 64,
                    guard_bits: 5,
                    guard: u64::MAX,
                },
            },
            FaultLabel::Capability,
            &[1, 2, 1, 4, 64, u64::MAX, 5][..],
        ),
        (
            Fault::UnknownSyscall {
                args: [10, 11, 12, 13, 14, 15, 16, 17],
                number: 18,
                pc: 19,
                sp: 20,
            },
            FaultLabel::UnknownSyscall,
            &[10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20][..],
        ),
        (
            Fault::UserException { pc: 21, sp: 22, spsr: 23, esr: 24 },
            FaultLabel::UserException,
            &[21, 22, 23, 24][..],
        ),
        (
            Fault::Timeout { badge: 25, consumed_ns: TimeNs::from(26) },
            FaultLabel::Timeout,
            &[25, 26][..],
        ),
        (
            Fault::Debug { pc: 27, kind: BreakpointType::Data, address: 28, slot: 29 },
            FaultLabel::Debug,
            &[27, 0, 28, 29][..],
        ),
        (
            Fault::Vm { pc: 30, address: 31, esr: 32, instruction: true },
            FaultLabel::Vm,
            &[30, 31, 32, 1][..],
        ),
    ] {
        let mut words = [u64::MAX; Fault::MAX_MRS];
        let info = fault.encode(words.len(), |index, value| words[index] = value);
        assert_eq!(info, MessageInfo::new(label.value(), 0, 0, expected.len() as u64));
        assert_eq!(&words[..expected.len()], expected);
        assert!(words[expected.len()..].iter().all(|&word| word == u64::MAX));
        assert_eq!(Fault::decode(info, &words), Ok(fault));
    }
}

#[test]
fn faults_with_missing_or_invalid_words_return_errors() {
    let fault = Fault::UnknownSyscall { args: [0; 8], number: 1, pc: 2, sp: 3 };
    let mut registers = [u64::MAX; 4];
    let info = fault.encode(registers.len(), |index, value| registers[index] = value);
    assert_eq!(info.nr_mrs(), 4);
    assert_eq!(
        Fault::decode(info, &registers),
        Err(FaultDecodeError::Truncated { expected: 11, actual: 4 })
    );

    let info = MessageInfo::new(FaultLabel::Capability.value(), 0, 0, 7);
    assert_eq!(
        Fault::decode(info, &[1, 2, 0, 4]),
        Err(FaultDecodeError::Truncated { expected: 7, actual: 4 })
    );
    assert_eq!(Fault::decode(info, &[1, 2, 0, 4, 65, 0, 0]), Err(FaultDecodeError::InvalidPayload));

    let lookup = LookupError::GuardMismatch { bits_left: 64, guard_bits: 5, guard: 9 };
    let info = Fault::encode_capability(1, 2, true, &lookup, 4, |index, word| {
        registers[index] = word;
    });
    assert_eq!(registers, [1, 2, 1, 4]);
    assert_eq!(info.nr_mrs(), 4);
    assert_eq!(
        Fault::decode(info, &registers),
        Err(FaultDecodeError::Truncated { expected: 7, actual: 4 })
    );

    let info = MessageInfo::new(FaultLabel::Vm.value(), 0, 0, 4);
    assert_eq!(Fault::decode(info, &[1, 2, 3, 2]), Err(FaultDecodeError::InvalidPayload));
    let info = MessageInfo::new(0, 0, 0, 0);
    assert_eq!(Fault::decode(info, &[]), Err(FaultDecodeError::UnknownLabel(0)));
}

#[test]
fn decode_reads_only_the_delivered_registers_and_buffer_words() {
    let info = MessageInfo::new(FaultLabel::UnknownSyscall.value(), 0, 0, 11);
    assert_eq!(
        Fault::decode_from(info, 4, |_| panic!("truncated payload was read")),
        Err(FaultDecodeError::Truncated { expected: 11, actual: 4 })
    );
    let registers = [17, 18, 19, 20];
    let tail = [21, 22, 23, 24, 25, 26, 27];
    assert_eq!(
        Fault::decode_from(info, 11, |index| if index < 4 {
            registers[index]
        } else {
            tail[index - 4]
        }),
        Ok(Fault::UnknownSyscall {
            args: [17, 18, 19, 20, 21, 22, 23, 24],
            number: 25,
            pc: 26,
            sp: 27
        })
    );
}
