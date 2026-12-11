//! 用自定义 panic 回调打印消息和源码位置。

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::hint;
use core::panic::PanicInfo;
use core::sync::atomic::{AtomicBool, Ordering};

use moana_std::boot::InitialCap;
use moana_std::cap::{self, Cap};

static DEMO_PANIC: AtomicBool = AtomicBool::new(false);

#[moana_std::main]
fn main() {
    if qruntime::cpuid() == 0 {
        DEMO_PANIC.store(true, Ordering::Relaxed);
        panic!("example panic");
    }
}

#[moana_std::panic]
fn on_panic(info: &PanicInfo<'_>) -> ! {
    // 只有在进入 main 后主动触发的 panic 才使用串口运行时。
    if DEMO_PANIC.swap(false, Ordering::Relaxed) {
        qruntime::println!("CPU0: panic handler: {}", info.message());
        if let Some(location) = info.location() {
            qruntime::println!("CPU0: at {location}");
        }
        qruntime::flush();
        // SAFETY: CPU0 的根任务持有启动电源能力，输出已经写入 UART。
        let _ = unsafe { cap::system_off(Cap::from(InitialCap::PowerControl.value())) };
    }
    loop {
        hint::spin_loop();
    }
}
