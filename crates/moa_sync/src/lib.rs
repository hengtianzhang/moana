//! Basic synchronization primitive types shared by the kernel and user space.
//!
//! [`FakeLock`] and [`InitOnce`] are guaranteed to be initialized and accessed under the caller's
//! control. The [`SeqCount`] is used to verify snapshot reads, and the write end is
//! synchronized by the caller.

#![no_std]

mod fakelock;
mod initonce;
mod seqcount;

pub use fakelock::{FakeLock, FakeLockGuard};
pub use initonce::InitOnce;
pub use seqcount::SeqCount;
