//! Test of fixed layout and bitfield encoding for IPC public types.

use core::mem::{MaybeUninit, align_of, offset_of, size_of};
use core::ptr;
use std::panic::{self, AssertUnwindSafe};

use moa_uapi::{Badge, Cap, Endpoint, IpcBuffer, MessageInfo};

const MESSAGE: MessageInfo = MessageInfo::received(0x12345, 5, 3, 122);

const _: () = {
    assert!(MESSAGE.value() == 0x12345bfa);
    assert!(MESSAGE.label() == 0x12345);
    assert!(MESSAGE.caps_unwrapped() == 5);
    assert!(MESSAGE.extra_caps() == 3);
    assert!(MESSAGE.nr_mrs() == 122);
    assert!(Badge::from(u64::MAX).value() == u64::MAX);
    let truncated = MessageInfo::received(u64::MAX, u64::MAX, u64::MAX, u64::MAX);
    assert!(truncated.value() == u64::MAX);
};

#[test]
fn register_values_have_one_word_representation() {
    assert_eq!(size_of::<Badge>(), 8);
    assert_eq!(align_of::<Badge>(), align_of::<u64>());
    assert_eq!(size_of::<MessageInfo>(), 8);
    assert_eq!(align_of::<MessageInfo>(), align_of::<u64>());
    for raw in [0, 1, 1 << 63, u64::MAX] {
        assert_eq!(Badge::from(raw).value(), raw);
        assert_eq!(MessageInfo::from(raw).value(), raw);
    }
}

#[test]
fn message_fields_match_the_wire_layout() {
    assert_eq!(MESSAGE.value(), 0x12345bfa);
    assert_eq!(MESSAGE.label(), 0x12345);
    assert_eq!(MESSAGE.caps_unwrapped(), 5);
    assert_eq!(MESSAGE.extra_caps(), 3);
    assert_eq!(MESSAGE.nr_mrs(), 122);
    assert_eq!(MessageInfo::received(MessageInfo::MAX_LABEL, 7, 3, 122).value(), u64::MAX - 5);

    for label in [0, 1, MessageInfo::MAX_LABEL] {
        for caps_unwrapped in 0..=7 {
            for extra_caps in 0..=3 {
                for nr_mrs in 0..=127 {
                    let info = MessageInfo::received(label, caps_unwrapped, extra_caps, nr_mrs);
                    assert_eq!(info.label(), label);
                    assert_eq!(info.caps_unwrapped(), caps_unwrapped);
                    assert_eq!(info.extra_caps(), extra_caps);
                    assert_eq!(info.nr_mrs(), nr_mrs);
                }
            }
        }
    }
}

#[test]
fn raw_decoding_preserves_out_of_range_message_lengths() {
    for length in 123..=127 {
        let info = MessageInfo::from(0x12345000 | length);
        assert_eq!(info.label(), 0x12345);
        assert_eq!(info.caps_unwrapped(), 0);
        assert_eq!(info.extra_caps(), 0);
        assert_eq!(info.nr_mrs(), length);
    }
    let all_bits = MessageInfo::from(u64::MAX);
    assert_eq!(all_bits.label(), (1 << 52) - 1);
    assert_eq!(all_bits.caps_unwrapped(), 7);
    assert_eq!(all_bits.extra_caps(), 3);
    assert_eq!(all_bits.nr_mrs(), 127);
}

#[test]
fn construction_truncates_fields_without_changing_adjacent_bits() {
    let label = (1 << 52) | 0x12345;
    assert_eq!(MessageInfo::new(label, 250).value(), 0x1234507a);
    assert_eq!(MessageInfo::with_caps(label, 7, 250).value(), 0x123451fa);

    for (fields, expected) in [
        ([1 << 52, 0, 0, 0], 0),
        ([0, 8, 0, 0], 0),
        ([0, 0, 4, 0], 0),
        ([0, 0, 0, 128], 0),
        ([0, 0, 0, 129], 1),
        ([u64::MAX, 0, 0, 0], 0xffff_ffff_ffff_f000),
        ([0, u64::MAX, 0, 0], 0xe00),
        ([0, 0, u64::MAX, 0], 0x180),
        ([0, 0, 0, u64::MAX], 0x7f),
        ([u64::MAX; 4], u64::MAX),
        ([(1 << 52) | 0x12345, 13, 7, 250], 0x12345bfa),
    ] {
        let info = MessageInfo::received(fields[0], fields[1], fields[2], fields[3]);
        assert_eq!(info.value(), expected, "incorrect truncation for {fields:?}");
    }
}

#[test]
fn ipc_buffer_matches_the_fixed_one_kibibyte_layout() {
    assert_eq!(IpcBuffer::SIZE, 1024);
    assert_eq!(IpcBuffer::ALIGN, 1024);
    assert_eq!(size_of::<IpcBuffer>(), 1024);
    assert_eq!(align_of::<IpcBuffer>(), 1024);
    assert_eq!(offset_of!(IpcBuffer, msg), 0x000);
    assert_eq!(offset_of!(IpcBuffer, caps_or_badges), 0x3d0);
    assert_eq!(offset_of!(IpcBuffer, receive_cnode), 0x3e8);
    assert_eq!(offset_of!(IpcBuffer, receive_index), 0x3f0);
    assert_eq!(offset_of!(IpcBuffer, receive_depth), 0x3f8);
    assert_eq!(MessageInfo::MAX_MRS, 122);
    assert_eq!(MessageInfo::MAX_EXTRA_CAPS, 3);
}

#[test]
fn ipc_buffer_initializes_storage_in_place() {
    let mut storage = MaybeUninit::<IpcBuffer>::uninit();
    let pointer = storage.as_mut_ptr();
    // SAFETY: Storage provides fully aligned exclusive memory with padding of non-zero bytes, yet
    // no type references are created.
    unsafe { pointer.write_bytes(0xa5, 1) };
    // SAFETY: Storage lives during the borrow period and is exclusively owned. Init accepts memory
    // that has not yet been initialized.
    let buffer = unsafe { IpcBuffer::init(pointer) };
    assert!(ptr::eq(buffer, pointer));
    assert_eq!(buffer.msg, [0; 122]);
    assert_eq!(buffer.caps_or_badges, [0; 3]);
    assert_eq!(buffer.receive_path(), (Cap::from(0), 0, 0));
}

#[test]
fn ipc_buffer_view_preserves_and_updates_existing_memory() {
    let mut storage = IpcBuffer {
        msg: [0x1234; 122],
        caps_or_badges: [0x5678; 3],
        receive_cnode: Cap::from(19),
        receive_index: 23,
        receive_depth: 64,
    };
    let pointer = &raw mut storage;
    // SAFETY: Storage is fully initialized and properly aligned. No other accesses or address
    // faults occur during the borrow period.
    let buffer = unsafe { IpcBuffer::from_ptr(pointer) };
    assert!(ptr::eq(buffer, pointer));
    assert_eq!(buffer.mr(4), 0x1234);
    assert_eq!(buffer.mr(121), 0x1234);
    assert_eq!(buffer.cap(2).value(), 0x5678);
    assert_eq!(buffer.receive_path(), (Cap::from(19), 23, 64));
    buffer.set_mr(121, u64::MAX);
    buffer.set_receive_path(Cap::from(47), 59, 32);
    assert_eq!(storage.msg[121], u64::MAX);
    assert_eq!(storage.receive_cnode.value(), 47);
    assert_eq!(storage.receive_index, 59);
    assert_eq!(storage.receive_depth, 32);
}

#[test]
fn ipc_buffer_accessors_use_the_abi_slots() {
    let mut storage = MaybeUninit::<IpcBuffer>::uninit();
    // SAFETY: Storage is a fully exclusive memory block properly aligned, whose lifetime covers the
    // following accesses.
    let buffer = unsafe { IpcBuffer::init(storage.as_mut_ptr()) };
    for index in [0, 4, 121] {
        buffer.set_mr(index, u64::MAX);
        assert_eq!(buffer.mr(index), u64::MAX);
        assert_eq!(buffer.msg[index], u64::MAX);
    }
    for index in 0..3 {
        let cap = Cap::<Endpoint>::from(u64::MAX - 1);
        buffer.set_cap(index, cap);
        assert_eq!(buffer.cap(index), cap.erase());
        assert_eq!(buffer.badge(index).value(), cap.value());
        assert_eq!(buffer.caps_or_badges[index], cap.value());
        buffer.set_badge(index, Badge::from(u64::MAX));
        assert_eq!(buffer.badge(index).value(), u64::MAX);
        assert_eq!(buffer.cap(index).value(), u64::MAX);
    }
    assert_eq!(buffer.receive_path(), (Cap::from(0), 0, 0));
}

#[test]
fn ipc_buffer_rejects_indices_that_would_reach_other_fields() {
    let mut storage = MaybeUninit::<IpcBuffer>::uninit();
    // SAFETY: Storage is a fully exclusive memory block properly aligned, whose lifetime covers the
    // following accesses.
    let buffer = unsafe { IpcBuffer::init(storage.as_mut_ptr()) };
    buffer.set_cap(0, Cap::<Endpoint>::from(17));
    buffer.set_receive_path(Cap::from(23), 31, 64);
    for index in [122, usize::MAX] {
        assert!(panic::catch_unwind(|| buffer.mr(index)).is_err());
        assert!(panic::catch_unwind(AssertUnwindSafe(|| buffer.set_mr(index, u64::MAX))).is_err());
    }
    for index in [3, usize::MAX] {
        assert!(panic::catch_unwind(|| buffer.cap(index)).is_err());
        assert!(panic::catch_unwind(|| buffer.badge(index)).is_err());
        assert!(
            panic::catch_unwind(AssertUnwindSafe(|| {
                buffer.set_cap(index, Cap::<Endpoint>::from(u64::MAX));
            }))
            .is_err()
        );
        assert!(
            panic::catch_unwind(AssertUnwindSafe(|| {
                buffer.set_badge(index, Badge::from(u64::MAX));
            }))
            .is_err()
        );
    }
    assert_eq!(buffer.cap(0).value(), 17);
    assert_eq!(buffer.receive_path(), (Cap::from(23), 31, 64));
}
