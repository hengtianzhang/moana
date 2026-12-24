//! Decode a fault from the received message words.

use moa_uapi::LookupError;
use moana_std::fault::{self, Fault, FaultDecodeError, FaultLabel};
use moana_std::ipc::MessageInfo;

#[test]
fn capability_decodes_each_lookup_detail() {
    for (kind, tail, reason) in [
        (1, &[][..], LookupError::InvalidRoot),
        (2, &[63][..], LookupError::MissingCapability { bits_left: 63 }),
        (3, &[63, 64][..], LookupError::DepthMismatch { bits_left: 63, required_bits: 64 }),
        (4, &[64, u64::MAX, 5][..], LookupError::GuardMismatch {
            bits_left: 64,
            guard_bits: 5,
            guard: u64::MAX,
        }),
    ] {
        let info = MessageInfo::new(FaultLabel::Capability.value(), 4 + tail.len() as u64);
        assert_eq!(
            fault::decode_fault(info, 1, 2, 1, kind, tail),
            Ok(Fault::Capability { pc: 1, address: 2, receive: true, reason })
        );
    }
    let info = MessageInfo::new(FaultLabel::Capability.value(), 7);
    assert_eq!(
        fault::decode_fault(info, 1, 2, 0, 4, &[]),
        Err(FaultDecodeError::Truncated { expected: 7, actual: 4 })
    );
    for tail in [[65, 0, 0], [64, 0, 65], [64, 0, 256], [64, 0, u64::MAX]] {
        assert_eq!(
            fault::decode_fault(info, 1, 2, 0, 4, &tail),
            Err(FaultDecodeError::InvalidPayload)
        );
    }
}

#[test]
fn unknown_syscall_reads_registers_and_owns_the_buffered_tail() {
    let info = MessageInfo::new(FaultLabel::UnknownSyscall.value(), 11);
    let mut tail = [14, 15, 16, 17, 18, 19, 20];
    let fault = fault::decode_fault(info, 10, 11, 12, 13, &tail).unwrap();
    tail.fill(0);
    assert_eq!(fault, Fault::UnknownSyscall {
        args: [10, 11, 12, 13, 14, 15, 16, 17],
        number: 18,
        pc: 19,
        sp: 20,
    });
    assert_eq!(
        fault::decode_fault(info, 0, 0, 0, 0, &tail[..1]),
        Err(FaultDecodeError::Truncated { expected: 11, actual: 5 })
    );
}

#[test]
fn vm_and_user_exception_use_their_own_register_layouts() {
    let vm = MessageInfo::new(FaultLabel::Vm.value(), 4);
    assert_eq!(
        fault::decode_fault(vm, 30, 31, 32, 1, &[]),
        Ok(Fault::Vm { pc: 30, address: 31, esr: 32, instruction: true })
    );
    assert_eq!(fault::decode_fault(vm, 30, 31, 32, 2, &[]), Err(FaultDecodeError::InvalidPayload));
    let exception = MessageInfo::new(FaultLabel::UserException.value(), 4);
    assert_eq!(
        fault::decode_fault(exception, 21, 22, 23, 24, &[]),
        Ok(Fault::UserException { pc: 21, sp: 22, spsr: 23, esr: 24 })
    );
}
