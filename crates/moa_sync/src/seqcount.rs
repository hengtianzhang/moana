//! Sequence counter [`SeqCount`].
//!
//! Readers obtain semantic observation sequence numbers, writers release semantic publication
//! sequence numbers.
//! Concurrent read-write data must use atomic operations or other synchronization. Writers must be
//! serialized, and a happens-before relationship must be established between adjacent writes, for
//! example, through the same lock handshake.
//! Count must not fully wrap during a single read. Pointer target must be kept alive separately.
//! When a writer is preempted, [`SeqCount::read_begin`] might wait indefinitely.
//! The interrupt handler in the same thread must not wait for a write that it itself interrupts.

use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering, fence};

/// A sequence counter with the same layout as [`AtomicU32`].
///
/// The atomic number can be borrowed from the existing atomic number in the ABI record via
/// [`Self::from_atomic`].
#[repr(transparent)]
#[derive(Debug)]
pub struct SeqCount {
    sequence: AtomicU32,
}

impl SeqCount {
    // Writer is externally synchronized and serialized, no RMW required. Reader still observes the
    // sequence number via atomic load.
    #[inline(always)]
    fn advance(&self, order: Ordering) {
        let next = self.sequence.load(Ordering::Relaxed).wrapping_add(1);
        self.sequence.store(next, order);
    }

    /// Create sequence counter
    pub const fn new() -> Self {
        Self { sequence: AtomicU32::new(0) }
    }

    /// Treat existing atomic sequence fields as sequence counters, used for ABI records
    /// declared as [`AtomicU32`].
    #[inline(always)]
    pub const fn from_atomic(sequence: &AtomicU32) -> &Self {
        // SAFETY: SeqCount is a transparent repr wrapping of AtomicU32 with identical layout and
        // validity. The returned reference reuses the lifetime of the input reference.
        unsafe { &*ptr::from_ref(sequence).cast::<Self>() }
    }

    /// Wait for even-numbered sequence, return the starting value for
    /// [`Self::read_retry`] to verify.
    ///
    /// # Panics
    ///
    /// On targets other than bare-metal `AArch64`, panic when reading a write-in-progress
    /// odd-numbered sequence.
    #[inline(always)]
    pub fn read_begin(&self) -> u32 {
        loop {
            let seq = self.sequence.load(Ordering::Acquire);
            if seq & 1 == 0 {
                return seq;
            }
            moa_barrier::cpu_relax();
        }
    }

    /// After the read end is completed, check if a retry is needed.
    #[inline(always)]
    pub fn read_retry(&self, start: u32) -> bool {
        // Acquire barrier ensures that prior reads of protected fields complete before
        // subsequent numbered reads.
        fence(Ordering::Acquire);
        self.sequence.load(Ordering::Relaxed) != start
    }

    /// Read the current sequence number without waiting for writers to complete (latch readers
    /// select a replica based on odd/even).
    #[inline(always)]
    pub fn read(&self) -> u32 {
        self.sequence.load(Ordering::Acquire)
    }

    /// Begin writing by publishing odd-numbered sequence numbers. The caller
    /// must serialise the write end.
    #[inline(always)]
    pub fn write_begin(&self) {
        self.advance(Ordering::Relaxed);
        // Release barriers make odd-numbered operations visible before subsequent writes to
        // protected fields.
        fence(Ordering::Release);
    }

    /// Complete the write, to release the semantic publish of even-numbered sequence.
    #[inline(always)]
    pub fn write_end(&self) {
        self.advance(Ordering::Release);
    }

    /// latch write barrier (for double-buffering switch)
    #[inline(always)]
    pub fn write_latch(&self) {
        self.advance(Ordering::Release);
        fence(Ordering::Release);
    }

    /// Write barrier (begin + end, does not protect data, only advances sequence number)
    #[inline(always)]
    pub fn write_barrier(&self) {
        self.write_begin();
        self.write_end();
    }
}

#[cfg(test)]
mod tests {
    use core::sync::atomic::{AtomicU32, Ordering};

    use super::SeqCount;

    #[test]
    fn advance_wraps_without_overflow_and_preserves_parity() {
        let seq = SeqCount { sequence: AtomicU32::new(u32::MAX - 1) };
        seq.advance(Ordering::Relaxed);
        assert_eq!(seq.sequence.load(Ordering::Relaxed), u32::MAX);
        seq.advance(Ordering::Relaxed);
        assert_eq!(seq.sequence.load(Ordering::Relaxed), 0);
        seq.advance(Ordering::Relaxed);
        assert_eq!(seq.sequence.load(Ordering::Relaxed), 1);
    }
}
