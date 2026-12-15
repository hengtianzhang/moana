//! 演示发送、等待和尝试接收 Notification。
//!
//! 两个 badge 按位合并，绑定与解绑会改变等待中的线程如何收到通知。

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
        // SAFETY: 根任务独占本示例建立的对象。
        unsafe { demonstrate() };
    });
}

unsafe fn demonstrate() {
    // SAFETY: 参数存活到线程挂起；通知及接收路径由根线程协调。
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let notification = setup.object(ObjectType::Notification, 0);
        let first = setup.badge(notification, CapRights::WRITE, 1);
        let second = setup.badge(notification, CapRights::WRITE, 2);
        // 读取前先发送两次通知，观察 badge 是否合并。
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

        // 解除绑定后，直接等待通知，同时核对端点接收者仍在等待消息。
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
    // SAFETY: 根线程保活参数，接收短消息不访问 IPC buffer。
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
