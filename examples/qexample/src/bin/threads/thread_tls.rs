//! Initialize two independent TLS blocks from the same image template.
//!
//! Each worker checks the initial `.tdata` and zero-filled `.tbss`, then updates its own copy.

#![no_std]
#![cfg_attr(not(test), no_main)]
#![feature(thread_local)]

use core::mem::offset_of;
use core::sync::atomic::{AtomicU64, Ordering};

use moana_std::cap::{self, Cap, ObjectType, UserContext, WriteRegistersFlags};
use moana_std::ipc::{self, IpcBuffer};
use moana_std::moa::sizes::Sizes;
use moana_std::tls::{TlsImage, thread_rodata};
use qsupport::{Setup, boot_info, park};

const STACK: u64 = u64::SZ_16M;
const STORAGE: usize = usize::SZ_32M;
const INITIAL: u64 = 0x1234;
const WORD: usize = size_of::<u64>();
const TP_WORD: usize = offset_of!(UserContext, tpidr_el0) / WORD;
const TAG_WORD: usize = offset_of!(UserContext, tpidrro_el0) / WORD;

#[thread_local]
static mut INITIALIZED: u64 = INITIAL;

#[thread_local]
static mut ZEROED: u64 = 0;

static DONE: AtomicU64 = AtomicU64::new(0);

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(demonstrate);
}

fn demonstrate() {
    let image = TlsImage::current();
    assert_eq!(image.size(), TlsImage::current_size());
    assert!(image.size() <= usize::SZ_4K && image.align() <= usize::SZ_4K);

    qruntime::println!(
        "CPU{}: Give each worker its own {}-byte thread-local storage (TLS)",
        qruntime::cpuid(),
        image.size()
    );
    // SAFETY: All TLS pages and stacks are individually mapped, with each worker thread exclusively
    // owning its own TLS.
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let done = setup.object(ObjectType::Notification, 0);
        DONE.store(done.value(), Ordering::Relaxed);
        for index in 0..2 {
            let start = STORAGE + index * usize::SZ_4K;
            setup.page(start as u64);
            // Use non-zero byte padding for storage to facilitate verification that TLS
            // initialization properly zeroizes .tbss.
            (start as *mut u8).write_bytes(0xa5, image.size());
            let tp = image.init(start as *mut u8);
            assert_eq!(tp.addr() % image.align(), 0);
            let worker = setup.object(ObjectType::Tcb, 0);
            let config = setup.thread_config(
                STACK + index as u64 * u64::SZ_4K,
                1,
                check_tls as *const () as u64,
                index as u64 + 1,
            );
            cap::tcb_configure(worker, &config).expect("configure TLS worker");
            setup.bind_fp(worker);
            setup.bind_timeslice(worker);

            let buffer = IpcBuffer::from_ptr(ipc::ipc_buffer());
            buffer.set_mr(TP_WORD, tp.addr() as u64);
            buffer.set_mr(TAG_WORD, config.arg0 + 100);
            cap::tcb_write_registers(worker, WriteRegistersFlags::empty(), TP_WORD as u64, 2)
                .expect("set TP and thread_rodata");
            qruntime::println!("  Start worker {} with a fresh TLS copy", index + 1);
            cap::tcb_resume(worker).expect("run TLS worker");
            cap::wait(done);
            cap::tcb_suspend(worker).expect("stop TLS worker");
        }
        assert_eq!((&raw const INITIALIZED).read_volatile(), INITIAL);
        assert_eq!((&raw const ZEROED).read_volatile(), 0);
    }
    qruntime::println!("  Root still sees its own initial values: {INITIAL:#x} and 0");
}

fn check_tls(index: u64) -> ! {
    // SAFETY: The creator initialized the template, TP, and read-only thread
    // registers for this thread.
    unsafe {
        assert_eq!((&raw const INITIALIZED).read_volatile(), INITIAL);
        assert_eq!((&raw const ZEROED).read_volatile(), 0);
        assert_eq!(thread_rodata(), index + 100);
        (&raw mut INITIALIZED).write_volatile(INITIAL + index);
        (&raw mut ZEROED).write_volatile(index);
        qruntime::println!(
            "  Worker {index}: started with {INITIAL:#x} and 0; set its own values to {:#x} and {index}",
            INITIAL + index
        );
        let done = Cap::from(DONE.load(Ordering::Relaxed));
        cap::signal(done);
        park()
    }
}
