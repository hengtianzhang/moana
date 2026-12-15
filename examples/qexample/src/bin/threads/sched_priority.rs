//! 演示修改两个就绪线程的优先级，交换它们的运行顺序。
//!
//! 用受限的授权 TCB 尝试设定更高优先级，观察最大控制优先级限制。

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::sync::atomic::{AtomicU64, Ordering};
use core::{array, ptr};

use moana_std::boot::InitialCap;
use moana_std::cap::{self, Cap, Error, Notification, ObjectType, Priority};
use moana_std::moa::sizes::Sizes;
use qsupport::{Setup, boot_info};

static ORDER: AtomicU64 = AtomicU64::new(0);

struct WorkerArgs {
    id: u64,
    done: Cap<Notification>,
    gate: Cap<Notification>,
}

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        // SAFETY: 根任务独占本示例建立的对象。
        unsafe { demonstrate() };
    });
}

unsafe fn demonstrate() {
    // SAFETY: 根线程优先级最高，能在让出 CPU 前配置两个就绪线程的优先级。
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let done = setup.object(ObjectType::Notification, 0);
        let authority = Cap::from(InitialCap::RootTcb.value());
        let limited = setup.object(ObjectType::Tcb, 0);
        let args: [WorkerArgs; 2] = array::from_fn(|index| WorkerArgs {
            id: index as u64 + 1,
            done,
            gate: setup.object(ObjectType::Notification, 0),
        });
        let workers = array::from_fn::<_, 2, _>(|index| {
            let thread = setup.object(ObjectType::Tcb, 0);
            let config = setup.thread_config(
                u64::SZ_16M + index as u64 * u64::SZ_4K,
                1,
                record as *const () as u64,
                ptr::from_ref(&args[index]) as u64,
            );
            cap::tcb_configure(thread, &config).expect("configure priority worker");
            setup.bind_timeslice(thread);
            setup.bind_fp(thread);
            cap::tcb_resume(thread).expect("make worker ready");
            thread
        });

        let low = Priority::from(100);
        let high = Priority::from(150);
        qruntime::println!(
            "CPU{}: Run two ready workers at priorities 100 and 150",
            qruntime::cpuid()
        );
        // 先降低授权 TCB 的控制上限，再尝试设置优先级。
        cap::tcb_set_mc_priority(limited, authority, low).expect("limit delegated authority");
        assert_eq!(
            cap::tcb_set_priority(workers[0], limited, high),
            Err(Error::OutOfRange { min: 0, max: low.value() }),
        );
        assert_eq!(
            cap::tcb_set_mc_priority(workers[0], limited, high),
            Err(Error::OutOfRange { min: 0, max: low.value() }),
        );
        cap::tcb_set_priority(workers[1], limited, low).expect("use delegated authority");
        cap::tcb_set_priority(workers[0], authority, high).expect("give worker 1 priority");
        cap::wait(done);
        cap::wait(done);
        assert_eq!(ORDER.swap(0, Ordering::AcqRel), 12);

        qruntime::println!("  Worker 1 had priority 150: ran 1 then 2. Swap the priorities");
        // 让两个工作线程同时就绪后，交换优先级再观察顺序。
        for arg in &args {
            cap::signal(arg.gate);
        }
        cap::tcb_set_priority(workers[1], authority, high).expect("raise worker 2");
        cap::tcb_set_priority(workers[0], authority, low).expect("lower worker 1");
        cap::wait(done);
        cap::wait(done);
        assert_eq!(ORDER.load(Ordering::Acquire), 21);
        qruntime::println!("  Worker 2 had priority 150: ran 2 then 1");
        qruntime::println!("  A delegated priority limit of 100 allowed 100 and rejected 150");
        for &worker in &workers {
            cap::tcb_suspend(worker).expect("stop priority worker");
        }
    }
}

fn record(arg: u64) -> ! {
    // SAFETY: 根线程保活该只读参数，两个线程在同一 CPU 上按优先级运行。
    unsafe {
        let args = &*(arg as *const WorkerArgs);
        loop {
            ORDER.store(ORDER.load(Ordering::Relaxed) * 10 + args.id, Ordering::Release);
            cap::signal(args.done);
            cap::wait(args.gate);
        }
    }
}
