//! Test of public method numbers, object types, and result codes for object calls.

use core::mem::{align_of, size_of};

use moa_uapi::{ErrorCode, ObjectType, UntypedOp};

const _: () = {
    assert!(UntypedOp::Retype.value() == 1);
    assert!(matches!(UntypedOp::try_from(1), Some(UntypedOp::Retype)));
    assert!(ObjectType::Page4K.value() == 14);
    assert!(matches!(ErrorCode::from(0), ErrorCode::NoError));
};

#[test]
fn creatable_object_numbers_match_the_moana_abi() {
    let expected = [
        (ObjectType::Untyped, 0),
        (ObjectType::CNode, 1),
        (ObjectType::Tcb, 2),
        (ObjectType::DebugContext, 3),
        (ObjectType::FpContext, 4),
        (ObjectType::Endpoint, 5),
        (ObjectType::Notification, 6),
        (ObjectType::Reply, 7),
        (ObjectType::SchedContext, 8),
        (ObjectType::IrqHandler, 9),
        (ObjectType::IpiSignal, 10),
        (ObjectType::AsidPool, 11),
        (ObjectType::VSpace, 12),
        (ObjectType::PageTable, 13),
        (ObjectType::Page4K, 14),
        (ObjectType::Page2M, 15),
        (ObjectType::Page1G, 16),
        (ObjectType::PmuContext, 17),
    ];
    assert_eq!(ObjectType::ALL.len(), expected.len());
    for (object, value) in expected {
        assert_eq!(object.value(), value);
        assert_eq!(ObjectType::try_from(value), Some(object));
    }
    for value in [18, 255, 1 << 32, (1 << 32) | ObjectType::Page4K.value(), u64::MAX] {
        assert_eq!(ObjectType::try_from(value), None);
    }
}

#[test]
fn object_result_numbers_are_fixed() {
    let expected = [
        (ErrorCode::NoError, 0),
        (ErrorCode::InvalidArgument, 1),
        (ErrorCode::InvalidCapability, 2),
        (ErrorCode::IllegalOperation, 3),
        (ErrorCode::RangeError, 4),
        (ErrorCode::AlignmentError, 5),
        (ErrorCode::FailedLookup, 6),
        (ErrorCode::TruncatedMessage, 7),
        (ErrorCode::DeleteFirst, 8),
        (ErrorCode::RevokeFirst, 9),
        (ErrorCode::NotEnoughMemory, 10),
        (ErrorCode::ResourceBusy, 11),
    ];
    assert_eq!(ErrorCode::ALL.len(), expected.len());
    for (error, value) in expected {
        assert_eq!(error.value(), value);
        assert_eq!(ErrorCode::try_from(value), Some(error));
    }
    for value in [12, 255, 1 << 32, (1 << 32) | 0xa, u64::MAX] {
        assert_eq!(ErrorCode::try_from(value), None);
    }
}

#[test]
fn untyped_has_one_method_with_a_bounded_batch() {
    assert_eq!(UntypedOp::ALL, [UntypedOp::Retype]);
    assert_eq!(UntypedOp::Retype.value(), 1);
    assert_eq!(UntypedOp::MAX_OBJECTS, 256);
    for value in [0, 2, (1 << 32) | 1, u64::MAX] {
        assert_eq!(UntypedOp::try_from(value), None);
    }
}

#[test]
fn invocation_values_have_one_word_representation() {
    assert_eq!(size_of::<ObjectType>(), 8);
    assert_eq!(align_of::<ObjectType>(), align_of::<u64>());
    assert_eq!(size_of::<ErrorCode>(), 8);
    assert_eq!(align_of::<ErrorCode>(), align_of::<u64>());
    assert_eq!(size_of::<UntypedOp>(), 8);
    assert_eq!(align_of::<UntypedOp>(), align_of::<u64>());
}
