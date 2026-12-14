//! 供内核和用户态共用的同步基础类型。
//!
//! [`FakeLock`] 和 [`InitOnce`] 由调用者保证初始化和访问约束。
//! [`SeqCount`] 用于校验读取快照，写端同步由调用者提供。

#![no_std]

mod fakelock;
mod initonce;
mod seqcount;

pub use fakelock::{FakeLock, FakeLockGuard};
pub use initonce::InitOnce;
pub use seqcount::SeqCount;
