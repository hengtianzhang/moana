//! 对象调用的公开方法号、对象类型和结果编码测试。

use core::mem::{align_of, size_of};

use moa_uapi::{ErrorCode, LookupError, ObjectType, UntypedOp};

const _: () = {
    assert!(UntypedOp::Retype.value() == 1);
    assert!(matches!(UntypedOp::try_from(1), Some(UntypedOp::Retype)));
    assert!(ObjectType::Page4K.value() == 9);
    assert!(matches!(ErrorCode::from(0), ErrorCode::NoError));
};

#[test]
fn creatable_object_numbers_match_the_moana_abi() {
    let expected = [
        (ObjectType::Untyped, 0),
        (ObjectType::Tcb, 1),
        (ObjectType::Endpoint, 2),
        (ObjectType::Notification, 3),
        (ObjectType::CNode, 4),
        (ObjectType::SchedContext, 5),
        (ObjectType::Reply, 6),
        (ObjectType::VSpace, 7),
        (ObjectType::PageTable, 8),
        (ObjectType::Page4K, 9),
        (ObjectType::Page2M, 10),
        (ObjectType::Page1G, 11),
        (ObjectType::DebugContext, 12),
        (ObjectType::FpContext, 13),
    ];
    assert_eq!(ObjectType::ALL.len(), expected.len());
    for (object, value) in expected {
        assert_eq!(object.value(), value);
        assert_eq!(ObjectType::try_from(value), Some(object));
    }
    for value in [14, 255, 1 << 32, (1 << 32) | 9, u64::MAX] {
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
fn lookup_failure_numbers_match_sel4_error_details() {
    for (reason, words, count) in [
        (LookupError::InvalidRoot, [1, 0, 0, 0], 1),
        (LookupError::MissingCapability { bits_left: 7 }, [2, 7, 0, 0], 2),
        (LookupError::DepthMismatch { bits_left: 7, required_bits: 9 }, [3, 7, 9, 0], 3),
        (LookupError::GuardMismatch { bits_left: 7, guard_bits: 9, guard: 2 }, [4, 7, 2, 9], 4),
    ] {
        let mut encoded = Vec::new();
        reason.encode(|word| encoded.push(word));
        assert_eq!(encoded, words[..count]);
        let [tag, left, detail, guard_bits] = words;
        assert_eq!(LookupError::decode(count, tag, left, detail, || guard_bits), Some(reason));
    }
    for tag in [0, 5, (1 << 32) | 1, u64::MAX] {
        assert_eq!(LookupError::decode(4, tag, 0, 0, || 0), None);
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
