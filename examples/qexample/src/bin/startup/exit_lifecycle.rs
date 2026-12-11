//! 输出根任务的生命周期，在所有核打印退出码后关机。

use moana_std::boot::{InitialCap, RootBootInfo, bootarg};
use moana_std::cap::{self, Cap};

#[used]
#[cfg_attr(
    all(target_arch = "aarch64", target_os = "none", target_abi = ""),
    unsafe(link_section = ".init_array")
)]
static CONSTRUCTOR: extern "C" fn() = construct;

#[used]
#[cfg_attr(
    all(target_arch = "aarch64", target_os = "none", target_abi = ""),
    unsafe(link_section = ".fini_array")
)]
static DESTRUCTOR: extern "C" fn() = destruct;

extern "C" fn construct() {
    qruntime::skip_auto_shutdown();
    qruntime::print_in_cpu_order(|| qruntime::println!("CPU{}: ctor", qruntime::cpuid()));
}

/// 从用户入口记录 `main` 阶段。
pub(super) fn enter_main() {
    qruntime::print_in_cpu_order(|| qruntime::println!("CPU{}: main", qruntime::cpuid()));
}

extern "C" fn destruct() {
    qruntime::print_in_cpu_order(|| qruntime::println!("CPU{}: fini", qruntime::cpuid()));
}

/// 记录退出码，最后一个输出的核关闭 QEMU。
///
/// # Panics
/// 关机或挂起操作失败，或已完成的根任务被恢复时触发。
pub(super) fn complete_exit(code: i32) -> ! {
    let cpu = qruntime::cpuid();
    qruntime::print_in_cpu_order(|| qruntime::println!("CPU{cpu}: exit({code})"));

    // SAFETY: 根任务的启动参数指向有效的 RootBootInfo。
    let info = unsafe { &*(bootarg() as *const RootBootInfo) };
    if u64::from(cpu) + 1 == info.cpu_count {
        // SAFETY: 顺序输出已提交所有核的退出消息，启动能力允许整机关机。
        unsafe { cap::system_off(Cap::from(InitialCap::PowerControl.value())) }
            .expect("power off QEMU");
    }

    // SAFETY: 退出回调已完成本核的工作，最后一个打印的核负责关机。
    unsafe { cap::tcb_suspend(Cap::from(InitialCap::RootTcb.value())) }
        .expect("suspend completed root task");
    unreachable!("the completed root task was resumed")
}
