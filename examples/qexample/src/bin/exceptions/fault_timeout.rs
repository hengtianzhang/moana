//! 演示通过专用端点接收调度预算耗尽事件。
//!
//! 工作线程持续占用 CPU，根线程读出调度上下文 badge 和消耗时间。

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::boot::InitialCap;
use moana_std::cap::{self, Cap, CapRights, ObjectType, SchedContextFlags, SchedParams};
use moana_std::fault;
use moana_std::ipc::Badge;
use moana_std::moa::sizes::Sizes;
use qsupport::{Setup, boot_info, millis, park};

const ENDPOINT_BADGE: u64 = 0x31;
const SC_BADGE: u64 = 0x84;

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        // SAFETY: 根任务独占本示例建立的对象。
        unsafe { demonstrate() };
    });
}

unsafe fn demonstrate() {
    // SAFETY: 工作线程只消耗自己的预算，超时后由独立根线程接收。
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let endpoint = setup.object(ObjectType::Endpoint, 0);
        let delivery = setup.badge(endpoint, CapRights::ALL, ENDPOINT_BADGE);
        let reply = setup.object(ObjectType::Reply, 0);
        let thread = setup.object(ObjectType::Tcb, 0);
        let config = setup.thread_config(u64::SZ_16M, 1, burn as *const () as u64, 0);
        cap::tcb_configure(thread, &config).expect("configure worker");
        cap::tcb_set_timeout_endpoint(thread, delivery).expect("bind timeout endpoint");
        setup.bind_fp(thread);
        let sc = setup.object(ObjectType::SchedContext, 2);
        // 给工作线程 1 ms 预算，等待 100 ms 的补充周期。
        let budget = millis(1);
        cap::sched_control_configure(
            Cap::from(InitialCap::SchedControl.value()),
            sc,
            &SchedParams {
                budget,
                period: millis(100),
                extra_refills: 0,
                badge: Badge::from(SC_BADGE),
                flags: SchedContextFlags::empty(),
            },
        )
        .expect("configure timeout badge and budget");
        cap::sched_context_bind(sc, thread.into()).expect("bind budget");
        qruntime::println!("CPU{}: Start a busy worker with 1 ms of CPU budget", qruntime::cpuid());
        cap::tcb_resume(thread).expect("start consuming budget");
        let (badge, timeout) = fault::recv_fault_timeout(endpoint, reply).expect("receive timeout");
        assert_eq!((badge.value(), timeout.badge), (ENDPOINT_BADGE, SC_BADGE));
        assert!(timeout.consumed_ns >= budget);
        cap::tcb_suspend(thread).expect("stop timed-out worker");
        qruntime::println!(
            "  Root received a timeout after {} ns of CPU time",
            timeout.consumed_ns.value()
        );
        qruntime::println!(
            "  Fault endpoint badge {:#x}, budget badge {:#x}",
            badge.value(),
            timeout.badge
        );
    }
}

fn burn(_: u64) -> ! {
    park()
}
