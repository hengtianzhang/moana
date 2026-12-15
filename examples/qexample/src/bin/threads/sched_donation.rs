//! 演示被动线程从调用者或 Notification 借用调度预算。
//!
//! 服务线程回复后归还调用者预算，等待线程则在再次阻塞时归还预算。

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
        // SAFETY: 根任务独占本示例建立的对象。
        unsafe { demonstrate() };
    });
}

unsafe fn demonstrate() {
    // SAFETY: 本核独占示例的 IPC 对象、线程及调度能力。
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        qruntime::println!("CPU{}: Run workers with borrowed CPU budget", qruntime::cpuid());
        call_server(&mut setup);
        notify_waiter(&mut setup);
    }
}

unsafe fn call_server(setup: &mut Setup) {
    // SAFETY: 参数与对象保持有效，直至根线程停止服务线程。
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
        // 用初始预算把服务线程启动到接收位置，然后解绑，使它成为被动线程。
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
    // SAFETY: 根线程独占对象的配置，服务线程只在已建立 Reply 时使用它。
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
    // SAFETY: 新 SC 初期由工作线程启动使用，随后只从指定 Notification 借出。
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
        // 首次阻塞把 SC 还给 Notification，此时只保留通知绑定。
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
    // SAFETY: 根线程保活参数，发送和接收对应同一组已分配的通知。
    unsafe {
        let args = &*(arg as *const WaiterArgs);
        ipc::try_send0_recv0(args.source.into(), READY, args.ready.erase());
        for _ in 0..2 {
            ipc::try_send0_recv0(args.source.into(), READY, args.done.erase());
        }
        park()
    }
}
