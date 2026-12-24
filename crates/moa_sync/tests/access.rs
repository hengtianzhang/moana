//! Access, resource release, and sharing constraints under external synchronization.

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
    // SAFETY: This thread is exclusive, with no references yet.
    unsafe { slot.set(Value { dropped: dropped.clone(), panic_on_drop: false }) };
    drop(slot);
    assert_eq!(dropped.load(Ordering::Relaxed), 1);
}

#[test]
fn replacing_initial_value_releases_both_owners() {
    let dropped = Arc::new(AtomicUsize::new(0));
    let slot = InitOnce::new(Value { dropped: dropped.clone(), panic_on_drop: false });
    // SAFETY: This thread is exclusive and does not borrow the old value.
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
        // SAFETY: This thread is exclusive and does not borrow the old value.
        unsafe { slot.set(Value { dropped: dropped.clone(), panic_on_drop: false }) };
    }));
    assert!(result.is_err());
    // SAFETY: Set stores a valid new value before the old value is destroyed.
    assert!(!unsafe { slot.get_ref() }.panic_on_drop);
    drop(slot);
    assert_eq!(dropped.load(Ordering::Relaxed), 2);
}

#[test]
fn published_values_support_concurrent_readers() {
    let text = InitOnce::uninit();
    let number = InitOnce::new(42u64);
    // SAFETY: Serially initialized before thread creation.
    unsafe { text.set(String::from("published")) };
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                // SAFETY: Publish threads previously written, do not modify or destruct after join.
                assert_eq!(unsafe { text.get_ref() }, "published");
                // SAFETY: Same as above.
                assert_eq!(unsafe { *number.get_ref() }, 42);
            });
        }
    });
}

#[test]
fn scalar_value_remains_at_offset_zero_for_boot_assembly() {
    let slot = InitOnce::new(0x0123_4567_89ab_cdefu64);
    let ptr = (&raw const slot).cast::<u64>();
    // SAFETY: The public repr(C) layout places the initialized u64 at offset 0, with
    // valid lifetime and alignment.
    assert_eq!(unsafe { ptr.read() }, 0x0123_4567_89ab_cdef);
}

#[test]
fn fake_lock_supports_serial_writes_and_shared_frozen_reads() {
    let data = FakeLock::new(vec![1, 2]);
    {
        // SAFETY: No threads or other borrowing yet.
        let mut guard = unsafe { data.fake_lock() };
        guard.push(3);
    }
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                // SAFETY: Thread creation publishes prior writes. All threads are read-only and no
                // modifications occur before termination.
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
                    // SAFETY: External mutex serializes all accesses, and guard is
                    // released before the mutex.
                    *unsafe { data.fake_lock() } += 1;
                }
            });
        }
    });
    // SAFETY: All writers have joined. No concurrent access.
    assert_eq!(*unsafe { data.get() }, 4_000);
}

#[test]
fn non_sync_contents_cannot_be_shared_through_the_containers() {
    trait Ambiguous<A> {
        fn marker() {}
    }
    impl<T: ?Sized> Ambiguous<()> for T {}
    impl<T: ?Sized + Sync> Ambiguous<u8> for T {}
    // If the container incorrectly implements Sync, these calls will fail to compile due to
    // ambiguity in the type parameters.
    let _ = <InitOnce<Cell<u32>> as Ambiguous<_>>::marker;
    let _ = <FakeLock<Cell<u32>> as Ambiguous<_>>::marker;
}
