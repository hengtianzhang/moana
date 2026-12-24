//! `SeqCount` public interface: when accessing ABI atomic fields via `from_atomic`, it follows the
//! same protocol as its own counter.

use core::sync::atomic::{AtomicU32, Ordering};

use moa_sync::SeqCount;

#[test]
fn atomic_view_shares_the_underlying_sequence() {
    let raw = AtomicU32::new(0);
    let seq = SeqCount::from_atomic(&raw);
    let start = seq.read_begin();
    seq.write_begin();
    assert_eq!(raw.load(Ordering::Relaxed) & 1, 1);
    seq.write_end();
    assert_eq!(raw.load(Ordering::Relaxed), 2);
    assert!(seq.read_retry(start));
    assert!(!seq.read_retry(seq.read_begin()));
}

#[test]
fn latch_advances_once_per_switch() {
    let seq = SeqCount::new();
    seq.write_latch();
    assert_eq!(seq.read(), 1);
    seq.write_latch();
    assert_eq!(seq.read(), 2);
}
