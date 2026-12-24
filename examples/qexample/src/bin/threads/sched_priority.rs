//! Reverse the execution order of two ready threads by changing their priorities.
//!
//! Try to exceed the authority TCB's maximum controlled priority and check the result.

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
        // SAFETY: The root task owns all objects used here exclusively.
        unsafe { demonstrate() };
    });
}

unsafe fn demonstrate() {
    // SAFETY: The root thread has the highest priority and can configure the priorities of two
    // ready threads before yielding CPU.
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
        // First reduce the control ceiling of the authorized TCB, then attempt to set the priority.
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
        // After having two worker threads ready, swap their priorities and observe the ordering.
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
    // SAFETY: The root thread keeps alive with read-only parameters, and two threads run on the
    // same CPU according to priority.
    unsafe {
        let args = &*(arg as *const WorkerArgs);
        loop {
            ORDER.store(ORDER.load(Ordering::Relaxed) * 10 + args.id, Ordering::Release);
            cap::signal(args.done);
            cap::wait(args.gate);
        }
    }
}
