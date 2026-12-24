//! Take CPU1 offline and use CPU0 to bring it back online.
//!
//! CPU1 resumes inside `offline` and reports its result through a shared page. Enable CPU hotplug
//! and start at least two cores.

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
    // SAFETY: Boot configuration provides each core with a dedicated coordination page. The example
    // only initiates offline and online operations for CPU1.
    unsafe { demonstrate() };
}

unsafe fn demonstrate() {
    // SAFETY: After coordination among cores, CPU1 is shut down, and during this period, no device
    // or other thread uses CPU1.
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
                // Tell CPU0 we are ready and wait for permission to go offline.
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
                // Use the value saved before going offline to check that CPU1 resumed in place.
                qruntime::println!(
                    "CPU1: Offline call returned after power-on; resumed with local value {before}"
                );
                result.store(before * 2, Ordering::Release);
                phase.store(3, Ordering::Release);
            },
            _ => wait_phase(phase, 3, timeout),
        }
    }
}

unsafe fn manage(control: Cap<PowerControl>, phase: &AtomicU64, result: &AtomicU64, timeout: Tick) {
    wait_phase(phase, 1, timeout);
    // SAFETY: CPU1 is in shared page preparation state, with CPU0 exclusively performing the
    // current online operation.
    unsafe {
        assert_eq!(cap::cpu_state(control, TARGET).expect("initial CPU1 state"), CpuState::Online);
        qruntime::println!("CPU0: CPU1 is online. Ask it to power itself off");
        phase.store(2, Ordering::Release);
        while cap::cpu_state(control, TARGET).expect("poll CPU1 offline") != CpuState::Off {
            assert!(counter() < timeout, "CPU1 did not power off");
            sched::yield_budget();
        }
        qruntime::println!("CPU0: CPU1 is off. Request power-on");
        cap::online(control, TARGET).expect("request CPU1 online");
        // After receiving a request, firmware may temporarily report Off, waiting for the power
        // state to transition to Online.
        let mut state = cap::cpu_state(control, TARGET).expect("query after CPU_ON");
        while state != CpuState::Online {
            assert!(counter() < timeout, "CPU1 did not come online");
            sched::yield_budget();
            state = cap::cpu_state(control, TARGET).expect("poll CPU1 online");
        }
        wait_phase(phase, 3, timeout);
        assert_eq!(cap::cpu_state(control, TARGET).expect("resumed state"), CpuState::Online);
        let value = result.load(Ordering::Acquire);
        assert_eq!(value, 42);
        qruntime::println!("CPU0: CPU1 is online and reported {value} through shared memory");
    }
}

fn wait_phase(phase: &AtomicU64, wanted: u64, timeout: Tick) {
    while phase.load(Ordering::Acquire) < wanted {
        assert!(counter() < timeout, "hotplug handshake timed out");
        sched::yield_budget();
    }
}
