//! 演示由 CPU0 管理 CPU1 的下线和上线。
//!
//! CPU1 上线后从 `offline` 调用返回，并通过共享页回报结果。
//! 运行配置须启动至少两个核，并提供 CPU 热插拔能力。

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::hint::black_box;
use core::sync::atomic::{AtomicU64, Ordering};

use moana_std::boot::InitialCap;
use moana_std::cap::{self, Cap, CpuState, Error, PowerControl};
use moana_std::moa::sizes::Sizes;
use moana_std::moa::time::Tick;
use moana_std::sched;
use qsupport::{Setup, boot_info, counter, millis, shared_page, tick_rate};

const TARGET: u64 = 1;

#[moana_std::main]
fn main() {
    // SAFETY: 启动配置为各核提供独立的协调页，示例只对 CPU1 发起下线和上线。
    unsafe { demonstrate() };
    qruntime::print_in_cpu_order(|| {
        if qruntime::cpuid() == 1 {
            qruntime::println!(
                "CPU1 continued from the original offline call and reported its result"
            );
        }
    });
}

unsafe fn demonstrate() {
    // SAFETY: 各核协调后 CPU1 才下线，期间没有设备和其他线程使用 CPU1。
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        assert!(setup.info.cpu_count > TARGET, "cpu_hotplug requires CPU1");
        let page = shared_page(&mut setup, usize::SZ_32M);
        let phase = &page[0];
        let result = &page[1];
        let control = Cap::from(InitialCap::PowerControl.value());
        let timeout = counter() + tick_rate().nanos_to_ticks_ceil(millis(3000)).unwrap();
        match u64::from(setup.info.cpuid) {
            0 => manage(control, phase, result, timeout),
            TARGET => {
                // 先告诉 CPU0 自己已进入示例，再等待下线许可。
                phase.store(1, Ordering::Release);
                wait_phase(phase, 2, timeout);
                let before = black_box(21);
                loop {
                    match cap::offline(control) {
                        Ok(()) => break,
                        Err(Error::ResourceBusy) => {
                            assert!(counter() < timeout, "CPU1 stayed busy");
                            sched::yield_budget();
                        },
                        Err(error) => panic!("offline CPU1: {error}"),
                    }
                }
                // 恢复后继续使用下线前的局部值，并发布计算结果。
                result.store(before * 2, Ordering::Release);
                phase.store(3, Ordering::Release);
            },
            _ => wait_phase(phase, 3, timeout),
        }
    }
}

unsafe fn manage(control: Cap<PowerControl>, phase: &AtomicU64, result: &AtomicU64, timeout: Tick) {
    wait_phase(phase, 1, timeout);
    // SAFETY: CPU1 已在共享页发布准备状态，由 CPU0 独占本轮上线操作。
    unsafe {
        assert_eq!(cap::cpu_state(control, TARGET).expect("initial CPU1 state"), CpuState::Online);
        qruntime::println!("CPU0 observed CPU1 online");
        phase.store(2, Ordering::Release);
        while cap::cpu_state(control, TARGET).expect("poll CPU1 offline") != CpuState::Off {
            assert!(counter() < timeout, "CPU1 did not power off");
            sched::yield_budget();
        }
        qruntime::println!("CPU0 observed CPU1 off; requesting CPU_ON");
        cap::online(control, TARGET).expect("request CPU1 online");
        // 固件接受请求后仍可能短暂报告 Off，等待电源状态转为 Online。
        let mut state = cap::cpu_state(control, TARGET).expect("query after CPU_ON");
        qruntime::println!("CPU0 observed {state:?} after CPU_ON");
        while state != CpuState::Online {
            assert!(counter() < timeout, "CPU1 did not come online");
            sched::yield_budget();
            state = cap::cpu_state(control, TARGET).expect("poll CPU1 online");
        }
        wait_phase(phase, 3, timeout);
        assert_eq!(cap::cpu_state(control, TARGET).expect("resumed state"), CpuState::Online);
        assert_eq!(result.load(Ordering::Acquire), 42);
        qruntime::println!("CPU0 received CPU1's resumed result: 42");
    }
}

fn wait_phase(phase: &AtomicU64, wanted: u64, timeout: Tick) {
    while phase.load(Ordering::Acquire) < wanted {
        assert!(counter() < timeout, "hotplug handshake timed out");
        sched::yield_budget();
    }
}
