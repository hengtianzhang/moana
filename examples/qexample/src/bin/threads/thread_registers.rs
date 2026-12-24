//! Access user contexts through the IPC buffer and copy selected registers.
//!
//! After the target thread runs, verify the copied `x0` against `TPIDRRO_EL0`.

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::mem::offset_of;
use core::sync::atomic::{AtomicU64, Ordering};

use moana_std::cap::{
    self, Cap, CopyRegistersFlags, ObjectType, ReadRegistersFlags, UserContext, WriteRegistersFlags,
};
use moana_std::ipc::{self, IpcBuffer};
use moana_std::moa::sizes::Sizes;
use moana_std::tls::thread_rodata;
use qsupport::{Setup, boot_info, park};

const X0: u64 = offset_of!(UserContext, x) as u64 / size_of::<u64>() as u64;
const THREAD_TAG: u64 = offset_of!(UserContext, tpidrro_el0) as u64 / size_of::<u64>() as u64;

static DONE_SLOT: AtomicU64 = AtomicU64::new(0);

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(demonstrate);
}

fn demonstrate() {
    // SAFETY: The root thread exclusively holds two TCBs, and target threads are permitted to
    // execute only after the context is configured.
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let source = setup.object(ObjectType::Tcb, 0);
        let target = setup.object(ObjectType::Tcb, 0);
        let ipc = ipc::ipc_buffer();
        assert_eq!(
            cap::tcb_read_registers(source, ReadRegistersFlags::SUSPEND_SOURCE, X0, 2)
                .expect("read initial context"),
            2,
        );
        assert_eq!(IpcBuffer::from_ptr(ipc).mr(0), UserContext::ZERO.x[0]);
        assert_eq!(IpcBuffer::from_ptr(ipc).mr(1), UserContext::ZERO.x[1]);

        qruntime::println!("CPU{}: Copy selected registers between two threads", qruntime::cpuid());
        qruntime::println!(
            "  Set source x0 = 0x1234, source x1 = 0x5678 and target x1 = 0x9abc. Copy x0 only"
        );
        // Write contexts for two threads, copying only the source thread's x0 to the destination.
        IpcBuffer::from_ptr(ipc).set_mr(0, 0x1234);
        IpcBuffer::from_ptr(ipc).set_mr(1, 0x5678);
        cap::tcb_write_registers(source, WriteRegistersFlags::empty(), X0, 2).expect("write x0/x1");
        IpcBuffer::from_ptr(ipc).set_mr(1, 0x9abc);
        cap::tcb_write_registers(target, WriteRegistersFlags::empty(), X0 + 1, 1)
            .expect("set target x1");
        cap::tcb_copy_registers(target, source, CopyRegistersFlags::SUSPEND_SOURCE, X0, 1)
            .expect("copy only x0");
        cap::tcb_read_registers(target, ReadRegistersFlags::empty(), X0, 2).expect("read target");
        assert_eq!(IpcBuffer::from_ptr(ipc).mr(0), 0x1234);
        assert_eq!(IpcBuffer::from_ptr(ipc).mr(1), 0x9abc);

        qruntime::println!("  Target readback: x0 = 0x1234, x1 = 0x9abc (unchanged)");
        let tag = usize::try_from(THREAD_TAG).unwrap();
        IpcBuffer::from_ptr(ipc).set_mr(tag, 0xcafe);
        cap::tcb_write_registers(source, WriteRegistersFlags::empty(), THREAD_TAG, 1)
            .expect("write TPIDRRO_EL0");
        cap::tcb_copy_registers(target, source, CopyRegistersFlags::empty(), THREAD_TAG, 1)
            .expect("copy TPIDRRO_EL0");
        cap::tcb_read_registers(target, ReadRegistersFlags::empty(), THREAD_TAG, 1)
            .expect("read TPIDRRO_EL0");
        assert_eq!(IpcBuffer::from_ptr(ipc).mr(tag), 0xcafe);

        qruntime::println!(
            "  Copied the read-only thread tag 0xcafe. Resume target while copying x0"
        );
        // When copying x0, restore the target thread, verifying the running entry parameters and
        // read-only registers.
        let done = setup.object(ObjectType::Notification, 0);
        DONE_SLOT.store(done.value(), Ordering::Relaxed);
        let config = setup.thread_config(u64::SZ_16M, 1, verify_running as *const () as u64, 0);
        cap::tcb_configure(target, &config).expect("configure copy target");
        setup.bind_fp(target);
        setup.bind_timeslice(target);
        cap::tcb_copy_registers(
            target,
            source,
            CopyRegistersFlags::SUSPEND_SOURCE | CopyRegistersFlags::RESUME_TARGET,
            X0,
            1,
        )
        .expect("copy x0 and resume target");
        cap::wait(done);
        cap::tcb_suspend(target).expect("stop copy target");
    }
    qruntime::println!("  Running target confirmed entry argument 0x1234 and thread tag 0xcafe");
}

fn verify_running(arg: u64) -> ! {
    assert_eq!(arg, 0x1234);
    assert_eq!(thread_rodata(), 0xcafe);
    // SAFETY: The root thread keeps the completion notification alive and waits for the signal
    // before suspending this thread.
    unsafe { cap::signal(Cap::from(DONE_SLOT.load(Ordering::Relaxed))) };
    park()
}
