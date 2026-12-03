//! 序列计数器 [`SeqCount`]——允许读者无锁重试、写者独占。
//!
//! 只使用 Rust 原子操作和内存屏障（fence），与架构无关，不依赖 per-CPU 或中断控制。
//! 读者以获取语义观察序号，写者以释放语义发布序号。
//! 内核与用户态可通过 [`SeqCount::from_atomic`] 以同一协议访问共享序列字段，
//! 双方无需各自实现。
//! 计数器只验证快照，不保护数据本身。并发读写的字段必须使用原子操作或其他合法同步，
//! 普通字段和 volatile 访问的数据竞争不会因重试而合法化。所有写接口必须外部串行化，
//! 且前一写者的更新须 happens-before 后一写者（如通过同一把锁交接）；
//! 一次读取期间计数不能完整回绕，指针所指对象的生命周期也必须另外保证。
//! 用户态写者被抢占时，`read_begin` 的读者可能长时间自旋；同线程中断重入也可能死锁。

use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering, fence};

/// 序列计数
///
/// 与 [`AtomicU32`] 布局相同，可直接作为共享记录中的序列字段使用。
#[repr(transparent)]
#[derive(Debug)]
pub struct SeqCount {
    sequence: AtomicU32,
}

impl SeqCount {
    // 写者已由外部同步串行化，无需 RMW；读者仍通过原子 load 观察序号。
    #[inline(always)]
    fn advance(&self, order: Ordering) {
        let next = self.sequence.load(Ordering::Relaxed).wrapping_add(1);
        self.sequence.store(next, order);
    }

    /// 创建序列计数
    pub const fn new() -> Self {
        Self { sequence: AtomicU32::new(0) }
    }

    /// 把已有的原子序列字段视为序列计数，用于 ABI 记录中声明为 [`AtomicU32`] 的字段。
    #[inline(always)]
    pub const fn from_atomic(sequence: &AtomicU32) -> &Self {
        // SAFETY: SeqCount 是 AtomicU32 的 repr(transparent) 包装，布局与有效性完全一致；
        // 返回引用沿用输入引用的生命周期。
        unsafe { &*ptr::from_ref(sequence).cast::<Self>() }
    }

    /// 读序列化开始，等待并返回偶数序号（用于 retry 判断）。
    ///
    /// # Panics
    /// 观察到写者进行中而需要自旋时，非 `AArch64` 裸机目标尚未实现处理器提示，会 panic。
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

    /// 读端结束后检查是否需要重试
    #[inline(always)]
    pub fn read_retry(&self, start: u32) -> bool {
        // 获取屏障使此前对受保护字段的读取先于下面的序号读取完成。
        fence(Ordering::Acquire);
        self.sequence.load(Ordering::Relaxed) != start
    }

    /// 读取当前序号，不等待写者结束（latch 读者按奇偶选择副本）。
    #[inline(always)]
    pub fn read(&self) -> u32 {
        self.sequence.load(Ordering::Acquire)
    }

    /// 写序列化开始（须在持有外部锁时调用）
    #[inline(always)]
    pub fn write_begin(&self) {
        self.advance(Ordering::Relaxed);
        // 释放屏障使奇数序号先于随后对受保护字段的写入可见。
        fence(Ordering::Release);
    }

    /// 写序列化结束
    #[inline(always)]
    pub fn write_end(&self) {
        self.advance(Ordering::Release);
    }

    /// latch 写屏障（双缓冲切换用）
    #[inline(always)]
    pub fn write_latch(&self) {
        self.advance(Ordering::Release);
        fence(Ordering::Release);
    }

    /// 写屏障（begin + end，不保护数据，只推进序号）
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
