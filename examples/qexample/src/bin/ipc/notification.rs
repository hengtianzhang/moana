//! Signal, wait for and poll a notification.
//!
//! Observe how signals combine badge bits and how binding changes which thread wakes up.

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::ptr;
use core::sync::atomic::{AtomicU64, Ordering};

use moana_std::cap::{self, Cap, CapRights, Notification, ObjectType};
use moana_std::ipc::{self, Endpoint, MessageInfo};
use moana_std::moa::sizes::Sizes;
use qsupport::{Setup, Worker, boot_info, park};

struct Receiver {
    ready: Cap<Notification>,
    endpoint: Cap<Endpoint>,
    bound: AtomicU64,
    endpoint_badge: AtomicU64,
}

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        // SAFETY: The root task owns all objects used here exclusively.
        unsafe { demonstrate() };
    });
}

unsafe fn demonstrate() {
    // SAFETY: Parameters live until thread suspension. Notification and reception paths are
    // coordinated by the root thread.
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let notification = setup.object(ObjectType::Notification, 0);
        let first = setup.badge(notification, CapRights::WRITE, 1);
        let second = setup.badge(notification, CapRights::WRITE, 2);
        // Send two notifications before reading, observe if badge is merged.
        qruntime::println!("CPU{}: Send badges 0x1 and 0x2 before waiting", qruntime::cpuid());
        cap::signal(first);
        cap::signal(second);
        let merged = cap::try_wait(notification).value();
        assert_eq!(merged, 3);
        qruntime::println!("  Notification received the merged badge {merged:#x}");
        assert_eq!(cap::try_wait(notification).value(), 0);

        let args = Receiver {
            ready: setup.object(ObjectType::Notification, 0),
            endpoint: setup.object(ObjectType::Endpoint, 0),
            bound: AtomicU64::new(0),
            endpoint_badge: AtomicU64::new(0),
        };
        let direct = setup.badge(args.endpoint, CapRights::WRITE | CapRights::GRANT_REPLY, 0x80);
        let mut worker = Worker::new(&mut setup, u64::SZ_16M, receive);
        qruntime::println!("  Bind the Notification to a worker waiting on an endpoint");
        cap::tcb_bind_notification(worker.tcb, notification).expect("bind notification");
        worker.start(ptr::from_ref(&args) as u64);

        cap::wait(args.ready);
        cap::signal(first);
        cap::wait(args.ready);
        let bound = args.bound.load(Ordering::Acquire);
        assert_eq!(bound, 1);
        qruntime::println!("  Worker woke with badge {bound:#x}. Unbind and send again");

        // After unbinding, directly wait for a notification while verifying that the endpoint
        // receiver is still waiting for a message.
        cap::tcb_unbind_notification(worker.tcb).expect("unbind notification");
        cap::signal(second);
        let pending = cap::wait(notification).value();
        assert_eq!(pending, 2);
        assert_eq!(args.endpoint_badge.load(Ordering::Acquire), 0);
        ipc::send0(direct.erase(), MessageInfo::new(0, 0));
        cap::wait(args.ready);
        assert_eq!(args.endpoint_badge.load(Ordering::Acquire), 0x80);
        cap::tcb_suspend(worker.tcb).expect("stop receiver");
        qruntime::println!(
            "  Badge {pending:#x} stayed on the Notification; the worker waited for IPC"
        );
    }
}

fn receive(arg: u64) -> ! {
    // SAFETY: The root thread keeps the arguments alive. Receiving a short message does
    // not access the IPC buffer.
    unsafe {
        let args = &*(arg as *const Receiver);
        let empty = MessageInfo::new(0, 0);
        let (badge, _) = ipc::try_send0_recv0(args.endpoint.into(), empty, args.ready.erase());
        args.bound.store(badge.value(), Ordering::Release);
        let (badge, _) = ipc::try_send0_recv0(args.endpoint.into(), empty, args.ready.erase());
        args.endpoint_badge.store(badge.value(), Ordering::Release);
        cap::signal(args.ready);
    }
    park()
}
