//! 演示通用计时器的 EVTSTRM 能力，用用户态 `WFE` 等待事件并采样等待时长。
//!
//! 通过 `HwCap::Evtstrm` 查询本核事件流。收到通告后采样八次，输出最长的等待时长。
//! 中断和其他事件也可结束等待。QEMU TCG 的采样仅反映仿真行为。

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::boot::HwCap;
use moana_std::moa::time::Tick;
use qsupport::{boot_info, counter, tick_rate};

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        let cpu = qruntime::cpuid();
        // SAFETY: 本示例的根任务入口接收内核交付的启动块。
        if !unsafe { boot_info() }.has_hwcap(HwCap::Evtstrm) {
            qruntime::println!("CPU{cpu}: Timer event stream is unavailable");
            return;
        }
        let rate = tick_rate();
        let mut longest = Tick::ZERO;
        for _ in 0..8 {
            // SAFETY: 本核已通告事件流，允许 EL0 执行 WFE。
            longest = longest.max(unsafe { sample_wait() });
        }
        let nanos = rate.saturating_ticks_to_nanos_floor(longest).value();
        qruntime::println!("CPU{cpu}: Event stream enabled, longest of 8 WFE samples {nanos} ns");
    });
}

unsafe fn sample_wait() -> Tick {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            // SAFETY: 调用者已核验事件流，先用本地事件清掉已有的等待标志。
            unsafe {
                core::arch::asm!("sevl", "wfe", options(nostack, preserves_flags));
            }
            let start = counter();
            // SAFETY: 本核允许 WFE，后续事件或中断可结束等待。
            unsafe {
                core::arch::asm!("wfe", options(nostack, preserves_flags));
            }
            counter() - start
        },
        _ => {
            let _ = counter;
            unreachable!()
        },
    }
}
