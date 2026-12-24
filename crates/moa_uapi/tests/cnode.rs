//! Test the public interface of `CNode` method indices, permission masks,
//! and capability annex data.

use core::mem::{align_of, size_of};

use moa_uapi::{Badge, CNodeOp, CapData, CapRights};

const READ_WRITE: CapRights = CapRights::READ.union(CapRights::WRITE);

const _: () = {
    assert!(CNodeOp::Rotate.value() == 5);
    assert!(matches!(CNodeOp::try_from(8), Some(CNodeOp::CancelBadgedSends)));
    assert!(READ_WRITE.value() == 3);
    assert!(READ_WRITE.intersection(CapRights::READ).value() == 2);
    assert!(CapRights::GRANT_REPLY.allows_reply_chain());
    assert!(CapData::cnode(0x12345, 42).value() == 0x48d16a);
    assert!(CapData::cnode(u64::MAX, u64::MAX).value() == u64::MAX);
    assert!(CapData::badge(Badge::from(u64::MAX)).value() == u64::MAX);
};

#[test]
fn cnode_method_numbers_match_the_moana_abi() {
    let expected = [
        (CNodeOp::Copy, 1),
        (CNodeOp::Mint, 2),
        (CNodeOp::Move, 3),
        (CNodeOp::Mutate, 4),
        (CNodeOp::Rotate, 5),
        (CNodeOp::Delete, 6),
        (CNodeOp::Revoke, 7),
        (CNodeOp::CancelBadgedSends, 8),
    ];
    assert_eq!(CNodeOp::ALL.len(), expected.len());
    for (index, (op, value)) in expected.into_iter().enumerate() {
        assert_eq!(CNodeOp::ALL[index], op);
        assert_eq!(op.value(), value);
        assert_eq!(CNodeOp::try_from(value), Some(op));
        assert_eq!(CNodeOp::from(value), op);
    }
    for value in [0, 9, 255, (1 << 32) | 1, (1 << 32) | 8, u64::MAX] {
        assert_eq!(CNodeOp::try_from(value), None);
    }
}

#[test]
fn rights_match_sel4_bit_positions() {
    assert_eq!(CapRights::NONE.value(), 0);
    assert_eq!(CapRights::WRITE.value(), 1);
    assert_eq!(CapRights::READ.value(), 2);
    assert_eq!(CapRights::GRANT.value(), 4);
    assert_eq!(CapRights::GRANT_REPLY.value(), 8);
    assert_eq!(CapRights::ALL.value(), 0xf);

    for value in 0..16 {
        let rights = CapRights::from(value);
        assert_eq!(rights.contains(CapRights::WRITE), value & 1 != 0);
        assert_eq!(rights.contains(CapRights::READ), value & 2 != 0);
        assert_eq!(rights.contains(CapRights::GRANT), value & 4 != 0);
        assert_eq!(rights.contains(CapRights::GRANT_REPLY), value & 8 != 0);
        assert_eq!(rights.allows_reply_chain(), value & 0xc != 0);
    }
}

#[test]
fn rights_combine_without_granting_bits_outside_the_masks() {
    for left in 0..16 {
        for right in 0..16 {
            let a = CapRights::from(left);
            let b = CapRights::from(right);
            assert_eq!((a | b).value(), left | right);
            assert_eq!((a & b).value(), left & right);
            assert_eq!(a.union(b), a | b);
            assert_eq!(a.intersection(b), a & b);
        }
    }
    assert_eq!(CapRights::READ | CapRights::WRITE, READ_WRITE);
    assert_eq!(CapRights::ALL & CapRights::NONE, CapRights::NONE);
}

#[test]
fn reserved_rights_bits_are_preserved_but_not_read_as_permissions() {
    let reserved = CapRights::from(!0xf);
    assert!(!reserved.contains(CapRights::WRITE));
    assert!(!reserved.contains(CapRights::READ));
    assert!(!reserved.contains(CapRights::GRANT));
    assert!(!reserved.contains(CapRights::GRANT_REPLY));
    assert!(!reserved.allows_reply_chain());
    assert_eq!((reserved | CapRights::READ).value(), !0xd);
    assert_eq!(reserved & CapRights::ALL, CapRights::NONE);
    assert_eq!(CapRights::from(u64::MAX).value(), u64::MAX);
}

#[test]
fn badge_data_preserves_all_64_bits() {
    for value in [0, 1, 63, 1 << 58, 1 << 63, u64::MAX] {
        assert_eq!(CapData::badge(Badge::from(value)).value(), value);
        assert_eq!(CapData::from(value).value(), value);
    }
}

#[test]
fn cnode_data_matches_the_58_bit_guard_and_6_bit_size_layout() {
    let data = CapData::cnode(0x12345, 42);
    assert_eq!(data.value(), 0x48d16a);
    assert_eq!(data.guard(), 0x12345);
    assert_eq!(data.guard_size(), 42);
    assert_eq!(CapData::GUARD_SIZE_BITS, 6);
    assert_eq!(CapData::MAX_GUARD_SIZE, 63);
    assert_eq!(CapData::MAX_GUARD, 0x03ff_ffff_ffff_ffff);

    for guard in [0, 1, 0x12345, CapData::MAX_GUARD] {
        for size in 0..64 {
            let data = CapData::cnode(guard, size);
            assert_eq!(data.guard(), guard);
            assert_eq!(data.guard_size(), size);
        }
    }
}

#[test]
fn cnode_data_truncates_fields_without_spilling_into_each_other() {
    for (guard, size, expected) in [
        (1 << 58, 0, 0),
        (0, 64, 0),
        (0, 65, 1),
        ((1 << 58) | 1, 65, 0x41),
        (u64::MAX, 0, 0xffff_ffff_ffff_ffc0),
        (0, u64::MAX, 0x3f),
        (u64::MAX, u64::MAX, u64::MAX),
    ] {
        assert_eq!(CapData::cnode(guard, size).value(), expected);
    }
}

#[test]
fn cnode_parameters_have_one_word_representation() {
    assert_eq!(size_of::<CNodeOp>(), 8);
    assert_eq!(align_of::<CNodeOp>(), align_of::<u64>());
    assert_eq!(size_of::<CapRights>(), 8);
    assert_eq!(align_of::<CapRights>(), align_of::<u64>());
    assert_eq!(size_of::<CapData>(), 8);
    assert_eq!(align_of::<CapData>(), align_of::<u64>());
}
