//! 演示 `AArch64` 的标量半精度加法。
//!
//! 从启动信息查询 `HwCap::Fphp`，再用 `FADD H` 计算并校验结果。

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::boot::HwCap;
use qsupport::boot_info;

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        let cpu = qruntime::cpuid();
        // SAFETY: 本示例的根任务入口接收内核交付的启动块。
        if !unsafe { boot_info() }.has_hwcap(HwCap::Fphp) {
            qruntime::println!("CPU{cpu}: scalar FP16 is unavailable");
            return;
        }

        let left = 0x3e00; // 1.5
        let right = 0x4080; // 2.25
        // SAFETY: 本核已通告 FPHP，根任务已绑定 FP 上下文。
        let sum = unsafe { add_half(left, right) };
        assert_eq!(sum, 0x4380);
        qruntime::println!("CPU{cpu}: scalar FP16 1.5 + 2.25 = 3.75 ({sum:#06x})");
    });
}

/// 两个操作数及结果均使用 IEEE 754 binary16 的位表示。
unsafe fn add_half(left: u32, right: u32) -> u32 {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            let sum: u32;
            // SAFETY: 调用者已确认标量 FP16 可用，指令只使用声明的寄存器。
            unsafe {
                core::arch::asm!(
                    ".arch_extension fp16",
                    "fmov h0, {left:w}",
                    "fmov h1, {right:w}",
                    "fadd h0, h0, h1",
                    "fmov {sum:w}, h0",
                    left = in(reg) left,
                    right = in(reg) right,
                    sum = lateout(reg) sum,
                    out("v0") _,
                    out("v1") _,
                    options(nomem, nostack, preserves_flags),
                );
            }
            sum
        },
        _ => {
            let _ = (left, right);
            unreachable!()
        },
    }
}
