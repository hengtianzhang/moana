//! 外部同步下的访问、资源释放及共享约束。

use core::cell::Cell;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use moa_sync::{FakeLock, InitOnce};

struct Value {
    dropped: Arc<AtomicUsize>,
    panic_on_drop: bool,
}

impl Drop for Value {
    fn drop(&mut self) {
        self.dropped.fetch_add(1, Ordering::Relaxed);
        assert!(!self.panic_on_drop, "intentional destructor panic");
    }
}

#[test]
fn uninitialized_storage_can_be_dropped() {
    drop(InitOnce::<Value>::uninit());
}

#[test]
fn initialized_storage_releases_its_value() {
    let dropped = Arc::new(AtomicUsize::new(0));
    let slot = InitOnce::uninit();
    // SAFETY: 本线程独占，尚无任何引用。
    unsafe { slot.set(Value { dropped: dropped.clone(), panic_on_drop: false }) };
    drop(slot);
    assert_eq!(dropped.load(Ordering::Relaxed), 1);
}

#[test]
fn replacing_initial_value_releases_both_owners() {
    let dropped = Arc::new(AtomicUsize::new(0));
    let slot = InitOnce::new(Value { dropped: dropped.clone(), panic_on_drop: false });
    // SAFETY: 本线程独占且未借用旧值。
    unsafe { slot.set(Value { dropped: dropped.clone(), panic_on_drop: false }) };
    assert_eq!(dropped.load(Ordering::Relaxed), 1);
    drop(slot);
    assert_eq!(dropped.load(Ordering::Relaxed), 2);
}

#[test]
fn panicking_old_destructor_leaves_the_new_value_owned() {
    let dropped = Arc::new(AtomicUsize::new(0));
    let slot = InitOnce::new(Value { dropped: dropped.clone(), panic_on_drop: true });
    let result = panic::catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: 本线程独占且未借用旧值。
        unsafe { slot.set(Value { dropped: dropped.clone(), panic_on_drop: false }) };
    }));
    assert!(result.is_err());
    // SAFETY: set 在析构旧值前已经保存有效的新值。
    assert!(!unsafe { slot.get_ref() }.panic_on_drop);
    drop(slot);
    assert_eq!(dropped.load(Ordering::Relaxed), 2);
}

#[test]
fn published_values_support_concurrent_readers() {
    let text = InitOnce::uninit();
    let number = InitOnce::new(42u64);
    // SAFETY: 在线程创建前串行初始化。
    unsafe { text.set(String::from("published")) };
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                // SAFETY: 创建线程发布先前写入，join 前不再修改或析构。
                assert_eq!(unsafe { text.get_ref() }, "published");
                // SAFETY: 同上。
                assert_eq!(unsafe { *number.get_ref() }, 42);
            });
        }
    });
}

#[test]
fn scalar_value_remains_at_offset_zero_for_boot_assembly() {
    let slot = InitOnce::new(0x0123_4567_89ab_cdefu64);
    let ptr = (&raw const slot).cast::<u64>();
    // SAFETY: 公开的 repr(C) 布局把已初始化的 u64 放在偏移 0，生命周期及对齐有效。
    assert_eq!(unsafe { ptr.read() }, 0x0123_4567_89ab_cdef);
}

#[test]
fn fake_lock_supports_serial_writes_and_shared_frozen_reads() {
    let data = FakeLock::new(vec![1, 2]);
    // SAFETY: 尚无线程和其他借用。
    let mut guard = unsafe { data.fake_lock() };
    guard.push(3);
    FakeLock::fake_unlock(guard);
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                // SAFETY: 线程创建发布先前写入；所有线程只读，结束前不再修改。
                assert_eq!(unsafe { data.get() }, &[1, 2, 3]);
            });
        }
    });
}

#[test]
fn fake_lock_can_use_external_mutual_exclusion() {
    let lock = Mutex::new(());
    let data = FakeLock::new(0usize);
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..1_000 {
                    let _held = lock.lock().unwrap();
                    // SAFETY: 外部 mutex 串行化全部访问，guard 先于 mutex 释放。
                    *unsafe { data.fake_lock() } += 1;
                }
            });
        }
    });
    // SAFETY: 所有写者已 join，无并发访问。
    assert_eq!(*unsafe { data.get() }, 4_000);
}

#[test]
fn non_sync_contents_cannot_be_shared_through_the_containers() {
    trait Ambiguous<A> {
        fn marker() {}
    }
    impl<T: ?Sized> Ambiguous<()> for T {}
    impl<T: ?Sized + Sync> Ambiguous<u8> for T {}
    // 若容器错误实现 Sync，这两个调用会因类型参数歧义而编译失败。
    let _ = <InitOnce<Cell<u32>> as Ambiguous<_>>::marker;
    let _ = <FakeLock<Cell<u32>> as Ambiguous<_>>::marker;
}
