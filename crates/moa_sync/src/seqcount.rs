//! 序列计数器 [`SeqCount`]。
//!
//! 读者以获取语义观察序号，写者以释放语义发布序号。
//! 并发读写的数据必须使用原子操作或其他同步。写者须串行化，
//! 并在相邻写入之间建立 happens-before 关系，例如通过同一把锁交接。
//! 一次读取期间计数不得完整回绕，指针目标须另行保活。
//! 写者被抢占时，[`SeqCount::read_begin`] 可能一直等待。
//! 同一线程的中断处理程序也不得等待被它打断的写入。

use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering, fence};

/// 与 [`AtomicU32`] 布局相同的序列计数器。
///
/// 可通过 [`Self::from_atomic`] 借用 ABI 记录中已有的原子序号。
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

    /// 等待偶数序号，返回供 [`Self::read_retry`] 检查的起始值。
    ///
    /// # Panics
    /// 在非 `AArch64` 裸机目标上，读到正在写入的奇数序号时 panic。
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

    /// 开始写入，先发布奇数序号。调用者须串行化写端。
    #[inline(always)]
    pub fn write_begin(&self) {
        self.advance(Ordering::Relaxed);
        // 释放屏障使奇数序号先于随后对受保护字段的写入可见。
        fence(Ordering::Release);
    }

    /// 完成写入，以释放语义发布偶数序号。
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
