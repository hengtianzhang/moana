//! 加载器同步原语。

mod spinlock;

pub use spinlock::{Spinlock, SpinlockGuard};
