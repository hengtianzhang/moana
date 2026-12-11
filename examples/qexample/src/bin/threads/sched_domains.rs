//! 演示配置两个调度域的循环表，并切换到指定表项。
//!
//! 通过工作线程留下的计数器读数确认它在自己的窗口内运行。
//! 启动配置须向本核提供至少两个调度域。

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
    // SAFETY: 根任务独占本核的调度域配置和示例工作线程。
    unsafe { demonstrate() };
    qruntime::print_in_cpu_order(|| {
        qruntime::println!(
            "CPU{}: Domain 1 (10 ms) alternated with domain 0 (20 ms)",
            qruntime::cpuid()
        );
        qruntime::println!(
            "  The domain 1 worker ran only after its first and next windows opened"
        );
    });
}

unsafe fn demonstrate() {
    // SAFETY: 工作线程使用独占栈，跨域记录通过原子字发布。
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
        // 工作线程先进入域 1 的就绪队列，此时仍在运行域 0。
        cap::tcb_resume(thread).expect("enqueue worker in domain 1");
        assert_eq!(VISITED.load(Ordering::Acquire), 0);

        let duration = millis(10);
        let rate = tick_rate();
        let window = rate.nanos_to_ticks_floor(duration).unwrap();
        cap::domain_schedule_configure(control, 0, 1, duration).expect("domain 1 window");
        cap::domain_schedule_configure(control, 1, 0, millis(20)).expect("domain 0 window");
        let before = counter();
        cap::domain_schedule_set_start(control, 0).expect("select domain 1 entry");
        let after = counter();
        assert_eq!(VISITED.load(Ordering::Acquire), 1);
        assert!(after - before >= window);
        check_window(before, after);

        // 回到域 0 后发出新标记，等域 1 的下一窗口再观察。
        let between = counter();
        REQUESTED.store(2, Ordering::Release);
        while VISITED.load(Ordering::Acquire) < 2 {
            sched::yield_budget();
        }
        let resumed = counter();
        check_window(between, resumed);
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
