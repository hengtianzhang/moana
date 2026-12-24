//! Lend a scheduling budget to a passive thread.
//!
//! A service thread returns the caller's budget when it replies. A thread borrowing from a
//! notification returns the budget when it next blocks.

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::ptr;

use moana_std::boot::InitialCap;
use moana_std::cap::{self, Cap, Error, Notification, ObjectType, SchedContext};
use moana_std::ipc::{self, Endpoint, MessageInfo, Reply};
use moana_std::moa::sizes::Sizes;
use qsupport::{Setup, boot_info, park};

const READY: MessageInfo = MessageInfo::new(0, 0);
const REQUEST: MessageInfo = MessageInfo::new(1, 1);
const RESPONSE: MessageInfo = MessageInfo::new(2, 1);

struct ServerArgs {
    ready: Cap<Notification>,
    endpoint: Cap<Endpoint>,
    reply: Cap<Reply>,
    client_sc: Cap<SchedContext>,
}

struct WaiterArgs {
    ready: Cap<Notification>,
    source: Cap<Notification>,
    done: Cap<Notification>,
}

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        // SAFETY: The root task owns all objects used here exclusively.
        unsafe { demonstrate() };
    });
}

unsafe fn demonstrate() {
    // SAFETY: This core's exclusive example IPC objects, threads, and scheduling capability.
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        qruntime::println!("CPU{}: Run workers with borrowed CPU budget", qruntime::cpuid());
        call_server(&mut setup);
        notify_waiter(&mut setup);
    }
}

unsafe fn call_server(setup: &mut Setup) {
    // SAFETY: Parameters and objects remain valid until the root thread stops the service thread.
    unsafe {
        let args = ServerArgs {
            ready: setup.object(ObjectType::Notification, 0),
            endpoint: setup.object(ObjectType::Endpoint, 0),
            reply: setup.object(ObjectType::Reply, 0),
            client_sc: Cap::from(InitialCap::RootSchedContext.value()),
        };
        let server = setup.object(ObjectType::Tcb, 0);
        let config = setup.thread_config(
            u64::SZ_16M,
            1,
            serve as *const () as u64,
            ptr::from_ref(&args) as u64,
        );
        cap::tcb_configure(server, &config).expect("configure server");
        setup.bind_fp(server);
        let bootstrap = setup.bind_timeslice(server);
        cap::tcb_resume(server).expect("start server");
        cap::wait(args.ready);
        // Start the service thread at the receive position using the initial budget, then unbind
        // it, making it a passive thread.
        cap::sched_context_unbind(bootstrap).expect("make endpoint server passive");

        qruntime::println!(
            "  Server has no budget of its own; each call lends it the caller's budget"
        );
        for request in [6, 17] {
            let (_, response, value) = ipc::call1_1(args.endpoint.erase(), REQUEST, request);
            assert_eq!(response, RESPONSE);
            assert_eq!(value, request + 1);
            qruntime::println!("  Call {request} -> reply {value}; budget returned to caller");
        }
        cap::tcb_suspend(server).expect("stop server");
    }
}

fn serve(arg: u64) -> ! {
    // SAFETY: Configuration for the root thread to exclusively own the object. Service threads use
    // it only when a Reply has been established.
    unsafe {
        let args = &*(arg as *const ServerArgs);
        let (_, mut header, mut value) =
            ipc::try_send0_recv_call1(args.endpoint.into(), READY, args.reply, args.ready.erase());
        loop {
            assert_eq!(header, REQUEST);
            assert_eq!(cap::sched_context_unbind(args.client_sc), Err(Error::IllegalOperation));
            (_, header, value) =
                ipc::reply1_recv_call1(args.endpoint.into(), RESPONSE, args.reply, value + 1);
        }
    }
}

unsafe fn notify_waiter(setup: &mut Setup) {
    // SAFETY: The new SC is initially started by the worker thread, and thereafter, it only borrows
    // from a specified Notification.
    unsafe {
        let args = WaiterArgs {
            ready: setup.object(ObjectType::Notification, 0),
            source: setup.object(ObjectType::Notification, 0),
            done: setup.object(ObjectType::Notification, 0),
        };
        let waiter = setup.object(ObjectType::Tcb, 0);
        let config = setup.thread_config(
            u64::SZ_16M + u64::SZ_4K,
            1,
            wait_twice as *const () as u64,
            ptr::from_ref(&args) as u64,
        );
        cap::tcb_configure(waiter, &config).expect("configure passive waiter");
        setup.bind_fp(waiter);
        let sc = setup.bind_timeslice(waiter);
        cap::sched_context_bind(sc, args.source.into()).expect("also bind SC to Notification");
        cap::tcb_resume(waiter).expect("start waiting thread");
        cap::wait(args.ready);
        // On the first block, return the SC to Notification, retaining only
        // the notification binding.
        assert_eq!(
            cap::sched_context_unbind_object(sc, waiter.into()),
            Err(Error::IllegalOperation)
        );
        qruntime::println!("  Bind budget to a Notification and signal the waiting worker twice");
        for wakeup in 1..=2 {
            cap::signal(args.source);
            cap::wait(args.done);
            qruntime::println!("  Signal {wakeup}: worker ran using the Notification's budget");
        }
        cap::tcb_suspend(waiter).expect("stop waiter");
        cap::sched_context_unbind_object(sc, args.source.into())
            .expect("remove Notification binding");
        assert_eq!(
            cap::sched_context_unbind_object(sc, args.source.into()),
            Err(Error::IllegalOperation),
        );
        cap::sched_context_unbind(sc).expect("unbind remaining associations");
    }
}

fn wait_twice(arg: u64) -> ! {
    // SAFETY: The root thread keeps the arguments alive. Both sender and receiver use the same set
    // of allocated notifications.
    unsafe {
        let args = &*(arg as *const WaiterArgs);
        ipc::try_send0_recv0(args.source.into(), READY, args.ready.erase());
        for _ in 0..2 {
            ipc::try_send0_recv0(args.source.into(), READY, args.done.erase());
        }
        park()
    }
}
