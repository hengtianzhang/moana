//! `AArch64` 用户寄存器传输布局。

use core::mem::{align_of, offset_of, size_of};

use moa_uapi::{FrameRegisters, IntegerRegisters, UserContext};

#[test]
fn register_offsets_follow_the_wire_order_without_padding() {
    let offsets = [
        offset_of!(UserContext, frame.pc),
        offset_of!(UserContext, frame.sp),
        offset_of!(UserContext, frame.spsr),
        offset_of!(UserContext, frame.x0),
        offset_of!(UserContext, frame.x1),
        offset_of!(UserContext, frame.x2),
        offset_of!(UserContext, frame.x3),
        offset_of!(UserContext, frame.x4),
        offset_of!(UserContext, frame.x5),
        offset_of!(UserContext, frame.x6),
        offset_of!(UserContext, frame.x7),
        offset_of!(UserContext, frame.x8),
        offset_of!(UserContext, frame.x16),
        offset_of!(UserContext, frame.x17),
        offset_of!(UserContext, frame.x18),
        offset_of!(UserContext, frame.x29),
        offset_of!(UserContext, frame.x30),
        offset_of!(UserContext, integer.x9),
        offset_of!(UserContext, integer.x10),
        offset_of!(UserContext, integer.x11),
        offset_of!(UserContext, integer.x12),
        offset_of!(UserContext, integer.x13),
        offset_of!(UserContext, integer.x14),
        offset_of!(UserContext, integer.x15),
        offset_of!(UserContext, integer.x19),
        offset_of!(UserContext, integer.x20),
        offset_of!(UserContext, integer.x21),
        offset_of!(UserContext, integer.x22),
        offset_of!(UserContext, integer.x23),
        offset_of!(UserContext, integer.x24),
        offset_of!(UserContext, integer.x25),
        offset_of!(UserContext, integer.x26),
        offset_of!(UserContext, integer.x27),
        offset_of!(UserContext, integer.x28),
        offset_of!(UserContext, integer.tpidr_el0),
        offset_of!(UserContext, integer.tpidrro_el0),
    ];
    for (index, offset) in offsets.into_iter().enumerate() {
        assert_eq!(offset, index * 8);
    }
    assert_eq!(UserContext::WORDS, 36);
    assert_eq!(size_of::<UserContext>(), 36 * 8);
    assert_eq!(align_of::<UserContext>(), align_of::<u64>());
}

#[test]
fn register_groups_are_contiguous_and_have_fixed_sizes() {
    assert_eq!(FrameRegisters::WORDS, 17);
    assert_eq!(IntegerRegisters::WORDS, 19);
    assert_eq!(size_of::<FrameRegisters>(), 17 * 8);
    assert_eq!(size_of::<IntegerRegisters>(), 19 * 8);
    assert_eq!(align_of::<FrameRegisters>(), align_of::<u64>());
    assert_eq!(align_of::<IntegerRegisters>(), align_of::<u64>());
    assert_eq!(offset_of!(UserContext, frame), 0);
    assert_eq!(offset_of!(UserContext, integer), 17 * 8);
}
