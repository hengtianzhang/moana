//! 演示安装自定义 `#[moana_std::panic]` 回调。
//!
//! 主动触发 panic 后，回调打印消息和源码位置，再关闭 QEMU。

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::panic::PanicInfo;
use core::sync::atomic::{AtomicBool, Ordering};

use moana_std::boot::InitialCap;
use moana_std::cap::{self, Cap};
use moana_std::moa::barrier::cpu_relax;

static DEMO_PANIC: AtomicBool = AtomicBool::new(false);

#[moana_std::main]
fn main() {
    if qruntime::cpuid() == 0 {
        // 进入 main 后再触发 panic，此时串口运行时已完成初始化。
        qruntime::println!("CPU0: Trigger an intentional panic in main");
        DEMO_PANIC.store(true, Ordering::Relaxed);
        panic!("example panic");
    }
}

#[moana_std::panic]
fn on_panic(info: &PanicInfo<'_>) -> ! {
    // 只有在进入 main 后主动触发的 panic 才使用串口运行时。
    if DEMO_PANIC.swap(false, Ordering::Relaxed) {
        qruntime::println!("  Custom handler received: {}", info.message());
        if let Some(location) = info.location() {
            qruntime::println!("  Panic location: {location}");
        }
        qruntime::flush();
        // SAFETY: CPU0 的根任务持有启动电源能力，输出已经写入 UART。
        let _ = unsafe { cap::system_off(Cap::from(InitialCap::PowerControl.value())) };
    }
    loop {
        cpu_relax();
    }
}
