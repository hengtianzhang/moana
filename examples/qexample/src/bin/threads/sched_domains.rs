//! Rotate between two scheduling domains and switch to a selected schedule entry.
//!
//! Check the worker's counter to verify that it runs in its assigned window. Configure at least two
//! domains on this core.

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::sync::atomic::{AtomicU64, Ordering};

use moana_std::boot::InitialCap;
use moana_std::cap::{self, Cap, ObjectType};
use moana_std::moa::sizes::Sizes;
use moana_std::moa::time::Tick;
use moana_std::sched;
use qsupport::{Setup, boot_info, counter, millis, tick_rate};

static REQUESTED: AtomicU64 = AtomicU64::new(1);
static START: AtomicU64 = AtomicU64::new(0);
static LAST: AtomicU64 = AtomicU64::new(0);
static VISITED: AtomicU64 = AtomicU64::new(0);

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        // SAFETY: The root task owns all objects used here exclusively.
        unsafe { demonstrate() };
    });
}

unsafe fn demonstrate() {
    // SAFETY: Worker threads use exclusive stacks, and cross-domain record publication is
    // performed via atomic word.
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        assert!(setup.info.domain_count >= 2, "sched_domains requires two boot domains");
        let control = Cap::from(InitialCap::DomainControl.value());
        let thread = setup.object(ObjectType::Tcb, 0);
        let config = setup.thread_config(u64::SZ_16M, 1, observe as *const () as u64, 0);
        cap::tcb_configure(thread, &config).expect("configure domain worker");
        setup.bind_timeslice(thread);
        setup.bind_fp(thread);
        cap::domain_set(control, thread, 1).expect("move worker to domain 1");
        // The worker thread first enters the ready queue of domain 1, at which point it is still
        // running in domain 0.
        cap::tcb_resume(thread).expect("enqueue worker in domain 1");
        assert_eq!(VISITED.load(Ordering::Acquire), 0);

        let duration = millis(10);
        let rate = tick_rate();
        let window = rate.nanos_to_ticks_floor(duration).unwrap();
        cap::domain_schedule_configure(control, 0, 1, duration).expect("domain 1 window");
        cap::domain_schedule_configure(control, 1, 0, millis(20)).expect("domain 0 window");
        qruntime::println!(
            "CPU{}: Worker queued in domain 1; root runs in domain 0",
            qruntime::cpuid()
        );
        qruntime::println!("  Start the cycle: domain 1 for 10 ms, domain 0 for 20 ms");
        let before = counter();
        cap::domain_schedule_set_start(control, 0).expect("select domain 1 entry");
        let after = counter();
        assert_eq!(VISITED.load(Ordering::Acquire), 1);
        assert!(after - before >= window);
        check_window(before, after);

        qruntime::println!("  Worker ran in the first domain 1 window. Wait for the next window");
        // After returning to domain 0, issue a new mark and wait for domain
        // 1's next window to observe.
        let between = counter();
        REQUESTED.store(2, Ordering::Release);
        while VISITED.load(Ordering::Acquire) < 2 {
            sched::yield_budget();
        }
        let resumed = counter();
        check_window(between, resumed);
        qruntime::println!("  Worker ran again when domain 1 reopened");
        cap::tcb_suspend(thread).expect("stop domain worker");
    }
}

fn check_window(before: Tick, after: Tick) {
    let first = Tick::from(START.load(Ordering::Acquire));
    let last = Tick::from(LAST.load(Ordering::Acquire));
    assert!(before <= first && first <= last && last <= after);
}

fn observe(_: u64) -> ! {
    let mut observed = 0;
    loop {
        let marker = REQUESTED.load(Ordering::Acquire);
        let now = counter().value();
        if observed != marker {
            observed = marker;
            START.store(now, Ordering::Release);
        }
        LAST.store(now, Ordering::Release);
        VISITED.store(observed, Ordering::Release);
    }
}
