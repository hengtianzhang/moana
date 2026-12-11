//! 收集各核准备状态后，由 CPU0 请求整机电源操作。

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::boot::InitialCap;
use moana_std::cap::{self, Cap};
use qsupport::park;

#[moana_std::main]
fn main() -> ! {
    let cpu = qruntime::cpuid();
    qruntime::print_in_cpu_order(|| qruntime::println!("CPU{cpu} finished its work"));
    qruntime::print_in_cpu_order(|| {
        if cpu == 0 {
            qruntime::println!("CPU0 requesting system shutdown via PowerControl");
        }
    });
    // SAFETY: 第二次会合确认各核工作均已结束，CPU0 持整机操作权限。
    unsafe {
        if cpu == 0 {
            cap::system_off(Cap::from(InitialCap::PowerControl.value())).expect("power command");
            unreachable!("firmware returned after the power command");
        }
        cap::tcb_suspend(Cap::from(InitialCap::RootTcb.value())).expect("park secondary root");
    }
    park()
}
