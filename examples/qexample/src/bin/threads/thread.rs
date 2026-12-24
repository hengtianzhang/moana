//! Set up a thread's stack, `CSpace`, `VSpace` and IPC buffer.
//!
//! The worker reports its entry arguments. The root thread suspends and resumes it, then delivers a
//! five-word message.

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::ptr;
use core::sync::atomic::{AtomicU64, Ordering};

use moana_std::cap::{self, Cap, Notification, ObjectType};
use moana_std::ipc::{self, Endpoint, IpcBuffer, MessageInfo};
use moana_std::moa::sizes::Sizes;
use qsupport::{Setup, boot_info, park};

const STACK: u64 = u64::SZ_16M;
const BUFFER: u64 = STACK + u64::SZ_4K;
const TAIL: u64 = 0x7654;

struct WorkerArgs {
    ready: Cap<Notification>,
    port: Cap<Endpoint>,
    entry_arg: AtomicU64,
    received: AtomicU64,
}

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        // SAFETY: The root task owns all objects used here exclusively.
        unsafe { demonstrate() };
    });
}

unsafe fn demonstrate() {
    // SAFETY: Parameters and mappings remain valid until the root thread suspends a worker thread.
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let args = WorkerArgs {
            ready: setup.object(ObjectType::Notification, 0),
            port: setup.object(ObjectType::Endpoint, 0),
            entry_arg: AtomicU64::new(0),
            received: AtomicU64::new(0),
        };
        let arg = ptr::from_ref(&args) as u64;
        let worker = setup.object(ObjectType::Tcb, 0);
        let config = setup.thread_config(STACK, 1, receive as *const () as u64, arg);
        let frame = setup.page(BUFFER);
        IpcBuffer::init(BUFFER as *mut IpcBuffer);

        // First batch configure threads, then individually set CSpace, VSpace, and message buffers.
        cap::tcb_configure(worker, &config).expect("configure thread");
        cap::tcb_set_cnode(worker, config.cnode, config.cnode_data).expect("set CSpace");
        cap::tcb_set_vspace(worker, config.vspace).expect("set VSpace");
        cap::tcb_set_ipc_buffer(worker, BUFFER, frame).expect("set IPC buffer");
        setup.bind_fp(worker);
        setup.bind_timeslice(worker);
        qruntime::println!(
            "CPU{}: Root starts a worker with its own stack and IPC buffer",
            qruntime::cpuid()
        );
        cap::tcb_resume(worker).expect("start worker");
        cap::wait(args.ready);
        assert_eq!(args.entry_arg.load(Ordering::Acquire), arg);

        // Compare the delivery behavior at the same endpoint when the receive thread
        // is suspended and resumed.
        qruntime::println!("  Worker confirmed its entry argument. Suspend it and try a send");
        cap::tcb_suspend(worker).expect("suspend worker");
        let message = MessageInfo::new(0, 5);
        IpcBuffer::from_ptr(ipc::ipc_buffer()).set_mr(4, TAIL);
        ipc::try_send4(args.port.erase(), message, 1, 2, 3, 4);
        assert_eq!(args.received.load(Ordering::Acquire), 0);
        qruntime::println!(
            "  No delivery while suspended. Resume and send [1, 2, 3, 4, {TAIL:#x}]"
        );
        cap::tcb_resume(worker).expect("resume worker");
        ipc::send4(args.port.erase(), message, 1, 2, 3, 4);
        cap::wait(args.ready);
        let received = args.received.load(Ordering::Acquire);
        assert_eq!(received, TAIL);
        qruntime::println!(
            "  Worker confirmed all five words; IPC buffer held the last word {received:#x}"
        );
        cap::tcb_suspend(worker).expect("stop worker");
    }
}

fn receive(arg: u64) -> ! {
    // SAFETY: The root thread keeps the arguments and mappings alive. Only this thread and the
    // kernel access its IPC buffer.
    unsafe {
        let args = &*(arg as *const WorkerArgs);
        args.entry_arg.store(arg, Ordering::Release);
        cap::signal(args.ready);
        let (_, info, a, b, c, d) = ipc::recv4(args.port.into());
        assert_eq!(info.nr_mrs(), 5);
        assert_eq!((a, b, c, d), (1, 2, 3, 4));
        let tail = IpcBuffer::from_ptr(BUFFER as *mut IpcBuffer).mr(4);
        args.received.store(tail, Ordering::Release);
        cap::signal(args.ready);
        park()
    }
}
