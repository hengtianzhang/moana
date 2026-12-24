//! Request a system reset with `PowerControl`.
//!
//! CPU0 requests reset once all root tasks have synchronized. With
//! `-no-reboot`, QEMU exits on reset.

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::boot::InitialCap;
use moana_std::cap::{self, Cap};
use qsupport::park;

#[moana_std::main]
fn main() -> ! {
    let cpu = qruntime::cpuid();
    // First, have all root tasks report readiness, then CPU0 issues a system-wide command.
    qruntime::print_in_cpu_order(|| qruntime::println!("CPU{cpu}: Root task ready for reset"));
    qruntime::print_in_cpu_order(|| {
        if cpu == 0 {
            qruntime::println!("CPU0: Call system_reset (QEMU exits with -no-reboot)");
        }
    });
    // SAFETY: Second rendezvous confirms all core operations are complete. CPU0 holds full machine
    // operation privileges.
    unsafe {
        if cpu == 0 {
            cap::system_reset(Cap::from(InitialCap::PowerControl.value())).expect("power command");
            unreachable!("firmware returned after the power command");
        }
        cap::tcb_suspend(Cap::from(InitialCap::RootTcb.value())).expect("park secondary root");
    }
    park()
}
