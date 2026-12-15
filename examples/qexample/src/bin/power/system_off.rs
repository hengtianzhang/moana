//! 演示通过 `PowerControl` 发起整机关机。
//!
//! 所有根任务完成协调后，由 CPU0 请求关机，QEMU 进程退出。

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::boot::InitialCap;
use moana_std::cap::{self, Cap};
use qsupport::park;

#[moana_std::main]
fn main() -> ! {
    let cpu = qruntime::cpuid();
    // 先让所有根任务报告就绪，再由 CPU0 发出整机命令。
    qruntime::print_in_cpu_order(|| qruntime::println!("CPU{cpu}: Root task ready to shut down"));
    qruntime::print_in_cpu_order(|| {
        if cpu == 0 {
            qruntime::println!("CPU0: Call system_off to power off QEMU");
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
