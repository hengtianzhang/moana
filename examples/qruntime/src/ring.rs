//! 本核线程提交记录，CPU0 独占消费。

use core::cell::UnsafeCell;
use core::fmt;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use moana_std::moa::sizes::Sizes;

const PAYLOAD: usize = 240;
const RECORDS: u32 = 64;

pub(super) struct Buffer {
    bytes: [u8; PAYLOAD],
    len: usize,
}

impl Buffer {
    pub(super) const fn new() -> Self {
        Self { bytes: [0; PAYLOAD], len: 0 }
    }

    pub(super) fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

impl fmt::Write for Buffer {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let mut len = text.len().min(self.bytes.len() - self.len);
        while !text.is_char_boundary(len) {
            len -= 1;
        }
        self.bytes[self.len..self.len + len].copy_from_slice(&text.as_bytes()[..len]);
        self.len += len;
        if len == text.len() { Ok(()) } else { Err(fmt::Error) }
    }
}

#[repr(C)]
struct Record {
    len: usize,
    bytes: [u8; PAYLOAD],
}

/// 每个缓冲区占四页，内存由 QEMU 从零开始提供。
#[repr(C, align(4096))]
pub(super) struct Ring {
    head: AtomicU32,
    tail: AtomicU32,
    writing: AtomicBool,
    dropped: AtomicU32,
    records: [UnsafeCell<Record>; RECORDS as usize],
}

impl Ring {
    pub(super) fn push(&self, bytes: &[u8]) -> bool {
        if bytes.is_empty() {
            return false;
        }
        if self.writing.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_err()
        {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        let head = self.head.load(Ordering::Relaxed);
        let tail = self.tail.load(Ordering::Acquire);
        let available = head.wrapping_sub(tail) < RECORDS;
        if available {
            // SAFETY: 本线程独占写端，消费者已通过 tail 放弃此槽。
            unsafe {
                let record = &mut *self.records[(head % RECORDS) as usize].get();
                record.len = bytes.len();
                record.bytes[..bytes.len()].copy_from_slice(bytes);
            }
            self.head.store(head.wrapping_add(1), Ordering::Release);
        } else {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
        self.writing.store(false, Ordering::Release);
        available
    }

    pub(super) fn head(&self) -> u32 {
        self.head.load(Ordering::Acquire)
    }

    pub(super) fn tail(&self) -> u32 {
        self.tail.load(Ordering::Acquire)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.tail() == self.head()
    }

    pub(super) fn dropped(&self) -> u32 {
        self.dropped.load(Ordering::Relaxed)
    }

    /// 唯一消费者调用，且环中须有记录。offset 保存当前记录已发送的字节数。
    pub(super) unsafe fn consume(
        &self,
        offset: &mut usize,
        limit: usize,
        write: impl FnOnce(&[u8]) -> usize,
    ) -> usize {
        let tail = self.tail.load(Ordering::Relaxed);
        // SAFETY: 此记录已发布，唯一消费者尚未推进 tail。
        let record = unsafe { &*self.records[(tail % RECORDS) as usize].get() };
        let bytes = &record.bytes[*offset..record.len];
        let written = write(&bytes[..bytes.len().min(limit)]);
        *offset += written;
        if *offset == record.len {
            *offset = 0;
            self.tail.store(tail.wrapping_add(1), Ordering::Release);
        }
        written
    }
}

// SAFETY: 写端由 writing 串行化，唯一消费者按 head 和 tail 同步记录的所有权。
unsafe impl Sync for Ring {}

const _: () = assert!(size_of::<Ring>() == usize::SZ_16K);

#[cfg(test)]
mod tests {
    use core::array;
    use core::cell::UnsafeCell;
    use core::sync::atomic::{AtomicBool, AtomicU32};

    use super::{PAYLOAD, RECORDS, Record, Ring};

    #[test]
    fn full_ring_preserves_partial_record_across_cursor_wrap() {
        let initial = u32::MAX - RECORDS / 2;
        let ring = Ring {
            head: AtomicU32::new(initial),
            tail: AtomicU32::new(initial),
            writing: AtomicBool::new(false),
            dropped: AtomicU32::new(0),
            records: array::from_fn(|_| UnsafeCell::new(Record { len: 0, bytes: [0; PAYLOAD] })),
        };
        for _ in 0..RECORDS {
            assert!(ring.push(b"record"));
        }
        assert!(!ring.push(b"dropped"));
        assert_eq!(ring.dropped(), 1);

        let mut offset = 0;
        // SAFETY: 测试线程是唯一消费者，环已填满。
        unsafe {
            ring.consume(&mut offset, 2, |bytes| {
                assert_eq!(bytes, b"re");
                bytes.len()
            });
            assert_eq!(ring.tail(), initial);
            ring.consume(&mut offset, PAYLOAD, |bytes| {
                assert_eq!(bytes, b"cord");
                bytes.len()
            });
        }
        assert_eq!(offset, 0);
        assert!(ring.push(b"after wrap"));
    }
}
