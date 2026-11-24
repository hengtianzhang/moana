//! 共用同步基础类型，不依赖内核 per-CPU 存储或中断控制。
//!
//! `FakeLock` 和 `InitOnce` 要求调用方保证串行初始化及访问约束；它们不提供并发互斥。
//! 内核自旋锁、读写锁及带写锁的序列锁由 `moana::sync` 提供。

#![no_std]

mod fakelock;
mod initonce;
mod seqcount;

pub use fakelock::{FakeLock, FakeLockGuard};
pub use initonce::InitOnce;
pub use seqcount::SeqCount;
