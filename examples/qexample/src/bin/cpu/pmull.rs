//! 演示 `AArch64` 的 `PMULL` 指令，将两个 64 位多项式相乘得到 128 位结果。
//!
//! 从启动信息查询 `HwCap::Pmull`，再执行无进位乘法并校验乘积。

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::boot::HwCap;
use qsupport::boot_info;

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        let cpu = qruntime::cpuid();
        // SAFETY: 本示例的根任务入口接收内核交付的启动块。
        if !unsafe { boot_info() }.has_hwcap(HwCap::Pmull) {
            qruntime::println!("CPU{cpu}: PMULL is unavailable");
            return;
        }

        let left = (1 << 63) | 0b11;
        let right = 0b11;
        // SAFETY: 本核已通告 PMULL，根任务已绑定 FP 上下文。
        let product = unsafe { carryless_multiply(left, right) };
        // (x⁶³ + x + 1)(x + 1) = x⁶⁴ + x⁶³ + x² + 1。
        assert_eq!(product, (1 << 64) | (1 << 63) | 0b101);
        qruntime::println!("CPU{cpu}: PMULL {left:#018x} * {right:#018x} = {product:#034x}");
    });
}

unsafe fn carryless_multiply(left: u64, right: u64) -> u128 {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            let low: u64;
            let high: u64;
            // SAFETY: 调用者已核验 PMULL，操作数和乘积均通过寄存器传递。
            unsafe {
                core::arch::asm!(
                    ".arch_extension aes",
                    "fmov d0, {left}",
                    "fmov d1, {right}",
                    "pmull v0.1q, v0.1d, v1.1d",
                    "umov {low}, v0.d[0]",
                    "umov {high}, v0.d[1]",
                    left = in(reg) left,
                    right = in(reg) right,
                    low = lateout(reg) low,
                    high = lateout(reg) high,
                    out("v0") _,
                    out("v1") _,
                    options(pure, nomem, nostack, preserves_flags),
                );
            }
            (u128::from(high) << 64) | u128::from(low)
        },
        _ => {
            let _ = (left, right);
            unreachable!()
        },
    }
}
