//! Compare round-robin, periodic and sporadic budgets.
//!
//! For each policy, run one worker and compare elapsed time with the CPU time charged to its
//! scheduling context.

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::ptr;
use core::sync::atomic::{AtomicU64, Ordering};

use moana_std::boot::InitialCap;
use moana_std::cap::{
    self, Cap, Notification, ObjectType, Priority, SchedContextFlags, SchedParams,
};
use moana_std::ipc::Badge;
use moana_std::moa::barrier::cpu_relax;
use moana_std::moa::sizes::Sizes;
use moana_std::moa::time::{Tick, TickRate, TimeNs};
use moana_std::sched;
use qsupport::{Setup, boot_info, counter, millis, tick_rate};

struct Work {
    done: Cap<Notification>,
    duration: Tick,
    elapsed: AtomicU64,
}

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        qruntime::println!("CPU{}: Scheduling budgets", qruntime::cpuid());
        // SAFETY: The root thread exclusively configures the worker thread
        // and its scheduling context.
        unsafe { demonstrate() };
    });
}

unsafe fn demonstrate() {
    // SAFETY: Each worker thread accesses only the exclusive stack and
    // parameters valid during runtime.
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let rate = tick_rate();
        let budget = millis(1);
        let ticks = rate.nanos_to_ticks_floor(budget).expect("budget ticks");
        assert!(rate.ticks_to_nanos_floor(ticks).unwrap() <= budget);
        qruntime::println!("  Budget: {} ns ({} hardware ticks)", budget.value(), ticks.value());
        qruntime::println!(
            "  {:<12} {:>12} {:>14} {:>14}",
            "Policy",
            "Period (ns)",
            "Elapsed (ns)",
            "CPU time (ns)"
        );
        for (index, (name, period, flags, extra_refills)) in [
            ("round robin", budget, SchedContextFlags::empty(), 0),
            ("periodic", millis(5), SchedContextFlags::empty(), 0),
            ("sporadic", millis(5), SchedContextFlags::SPORADIC, 4),
        ]
        .iter()
        .enumerate()
        {
            let params = SchedParams {
                budget,
                period: *period,
                extra_refills: *extra_refills,
                badge: Badge::from(0),
                flags: *flags,
            };
            let elapsed = run(&mut setup, index, &params, &rate);
            qruntime::println!(
                "  {name:<12} {:>12} {:>14} {:>14}",
                period.value(),
                elapsed.0.value(),
                elapsed.1.value()
            );
        }
    }
}

unsafe fn run(
    setup: &mut Setup,
    index: usize,
    params: &SchedParams,
    rate: &TickRate,
) -> (TimeNs, TimeNs) {
    // SAFETY: The root thread keeps alive parameters to worker thread suspension, and exclusively
    // holds the scheduling capability and IPC buffer.
    unsafe {
        let work = Work {
            done: setup.object(ObjectType::Notification, 0),
            duration: rate.nanos_to_ticks_ceil(millis(14)).expect("sample duration"),
            elapsed: AtomicU64::new(0),
        };
        let thread = setup.object(ObjectType::Tcb, 0);
        let config = setup.thread_config(
            u64::SZ_16M + index as u64 * u64::SZ_4K,
            1,
            work_for_window as *const () as u64,
            ptr::from_ref(&work) as u64,
        );
        cap::tcb_configure(thread, &config).expect("configure budget worker");
        cap::tcb_set_priority(thread, Cap::from(InitialCap::RootTcb.value()), Priority::MAX)
            .expect("allow direct yield to worker");
        setup.bind_fp(thread);
        let sc = setup.object(ObjectType::SchedContext, params.extra_refills + 2);
        cap::sched_control_configure(Cap::from(InitialCap::SchedControl.value()), sc, params)
            .expect("configure budget and replenishment");
        cap::sched_context_bind(sc, thread.into()).expect("bind worker SC");
        cap::tcb_resume(thread).expect("run budget worker");
        // Add the time yielded directly and the overhead measured later.
        let yielded = cap::sched_context_yield_to(sc).expect("yield to worker SC");
        cap::wait(work.done);
        cap::tcb_suspend(thread).expect("stop budget worker");
        let remainder = cap::sched_context_consumed(sc).expect("read remaining consumption");
        let consumed = TimeNs::from(yielded.value() + remainder.value());
        let elapsed =
            rate.saturating_ticks_to_nanos_floor(Tick::from(work.elapsed.load(Ordering::Acquire)));
        assert!(consumed.value() > 0 && elapsed >= millis(14));
        if params.period > params.budget {
            assert!(consumed < elapsed, "periodic budget should throttle the worker");
        }
        sched::yield_budget();
        (elapsed, consumed)
    }
}

fn work_for_window(arg: u64) -> ! {
    // SAFETY: Parameters and notifications are kept alive by the root thread. Elapsed is the only
    // writable shared field between the two threads.
    unsafe {
        let work = &*(arg as *const Work);
        let start = counter();
        let mut now = start;
        while now - start < work.duration {
            cpu_relax();
            now = counter();
        }
        work.elapsed.store((now - start).value(), Ordering::Release);
        cap::signal(work.done);
        loop {
            sched::yield_budget();
        }
    }
}
