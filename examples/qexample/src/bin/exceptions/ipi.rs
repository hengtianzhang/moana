//! 演示配置和使用 `IpiSignal`，按逻辑核掩码发送 SGI。
//!
//! 每核向自身和全体发送核间通知。多核配置还会定向通知另一个核。

#![no_std]
#![cfg_attr(not(test), no_main)]
#![feature(const_trait_impl, integer_widen_truncate)]

use core::sync::atomic::{AtomicU64, Ordering};

use moana_std::boot::InitialCap;
use moana_std::cap::{self, Cap, CapRights, IpiNumber, IrqHandler, Notification, ObjectType};
use moana_std::ipc::MessageInfo;
use moana_std::moa::sizes::Sizes;
use moana_std::sched;
use qsupport::{Setup, boot_info, shared_page};

const SGI: u64 = 13;
const BADGE: u64 = 0x04;

#[moana_std::main]
fn main() {
    // SAFETY: 启动配置为本例保留 SGI 13 和初始为零的协调页。
    unsafe { demonstrate() };
}

unsafe fn demonstrate() {
    // SAFETY: 每核独占本地处理器和通知，全体核通过单调的轮次计数协调。
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let online = &shared_page(&mut setup, usize::SZ_32M)[0];
        let cpu = u64::from(setup.info.cpuid);
        let cpus = setup.info.cpu_count;
        let next = (cpu + 1) % cpus;
        let irq = Cap::from(InitialCap::IrqControl.value());
        let handler = setup.object(ObjectType::IrqHandler, 0);
        let notification = setup.object(ObjectType::Notification, 0);
        let receive_cap = setup.badge(notification, CapRights::WRITE, BADGE);
        cap::irq_control_configure_handler(irq, handler, SGI).expect("configure SGI");
        cap::irq_handler_set_notification(handler, receive_cap).expect("bind IPI notification");
        cap::irq_handler_ack(handler).expect("enable SGI");

        let own = setup.object(ObjectType::IpiSignal, 0);
        let remote = setup.object(ObjectType::IpiSignal, 0);
        let all = setup.object(ObjectType::IpiSignal, 0);
        let number = IpiNumber::try_from(SGI).unwrap();
        let bits = u64::from(u64::BITS);
        let count = usize::try_from(cpus.div_ceil(bits)).unwrap();
        let mut mask = [0; MessageInfo::MAX_MRS.truncate::<u16>() as usize - 1];
        // 为单核目标只置一位，随后构造覆盖全部参与核的掩码。
        for (signal, target) in [(own, cpu), (remote, next)] {
            let word = usize::try_from(target / bits).unwrap();
            mask[word] = 1 << (target % bits);
            cap::irq_control_configure_ipi_signal(irq, signal, number, &mask[..count])
                .expect("configure single-target mask");
            mask[word] = 0;
        }
        mask[..count].fill(u64::MAX);
        mask[count - 1] >>= (bits - cpus % bits) % bits;
        cap::irq_control_configure_ipi_signal(irq, all, number, &mask[..count])
            .expect("configure group mask");

        // 按发送核依次执行每种掩码，以便区分预期接收者。
        let mut arrived = 0;
        sync(online, &mut arrived, cpus);
        // 展示 CPU0 的发送，其余核执行相同的检查。
        if cpu == 0 {
            qruntime::println!("CPU0: Send interrupt {SGI} to itself");
        }
        for source in 0..cpus {
            if source == cpu {
                cap::ipi_signal(own);
            }
            check_round(online, &mut arrived, cpus, handler, notification, source == cpu);
        }
        if cpu == 0 {
            qruntime::println!("  Only the sending CPU received badge {BADGE:#x}");
        }
        if cpus > 1 {
            if cpu == 0 {
                qruntime::println!("CPU0: Send interrupt {SGI} to CPU{next} only");
            }
            for source in 0..cpus {
                if source == cpu {
                    cap::ipi_signal(remote);
                }
                check_round(
                    online,
                    &mut arrived,
                    cpus,
                    handler,
                    notification,
                    (source + 1) % cpus == cpu,
                );
            }
            if cpu == 0 {
                qruntime::println!("  Only the selected CPU received badge {BADGE:#x}");
            }
        }
        if cpu == 0 {
            qruntime::println!("CPU0: Send interrupt {SGI} to all {cpus} CPUs");
        }
        for source in 0..cpus {
            if source == cpu {
                cap::ipi_signal(all);
            }
            check_round(online, &mut arrived, cpus, handler, notification, true);
        }
        if cpu == 0 {
            qruntime::println!("  All {cpus} CPUs received badge {BADGE:#x}");
        }
    }
}

unsafe fn check_round(
    online: &AtomicU64,
    arrived: &mut u64,
    cpus: u64,
    handler: Cap<IrqHandler>,
    notification: Cap<Notification>,
    expected: bool,
) {
    // SAFETY: 本核独占中断通知和 handler；第二次会合前没有下一轮发送。
    unsafe {
        if expected {
            assert_eq!(cap::wait(notification).value(), BADGE);
            cap::irq_handler_ack(handler).expect("acknowledge IPI");
        }
        sync(online, arrived, cpus);
        assert_eq!(cap::try_wait(notification).value(), 0);
        sync(online, arrived, cpus);
    }
}

fn sync(online: &AtomicU64, arrived: &mut u64, cpus: u64) {
    *arrived += cpus;
    online.fetch_add(1, Ordering::AcqRel);
    while online.load(Ordering::Acquire) < *arrived {
        sched::yield_budget();
    }
}
