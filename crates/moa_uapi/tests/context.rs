//! `AArch64` user register transfer layout.

use core::mem::{align_of, offset_of, size_of};

use moa_uapi::UserContext;

#[test]
fn user_register_layout_matches_the_trap_frame_offsets() {
    assert_eq!(offset_of!(UserContext, x), 0);
    assert_eq!(offset_of!(UserContext, sp), 31 * 8);
    assert_eq!(offset_of!(UserContext, pc), 32 * 8);
    assert_eq!(offset_of!(UserContext, spsr), 33 * 8);
    assert_eq!(UserContext::RESERVED_OFFSET, 34 * 8);
    assert_eq!(offset_of!(UserContext, tpidr_el0), 35 * 8);
    assert_eq!(offset_of!(UserContext, tpidrro_el0), 36 * 8);
    assert_eq!(UserContext::WORDS, 37);
    assert_eq!(size_of::<UserContext>(), 37 * 8);
    assert_eq!(align_of::<UserContext>(), align_of::<u64>());
}
