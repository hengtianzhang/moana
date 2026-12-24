//! Check the 128-bit carryless product of two 64-bit polynomials.
//!
//! Check `HwCap::Pmull` before executing `PMULL`.

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::boot::HwCap;
use qsupport::boot_info;

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        let cpu = qruntime::cpuid();
        // SAFETY: The root task entry in this example receives the boot
        // block delivered by the kernel.
        if !unsafe { boot_info() }.has_hwcap(HwCap::Pmull) {
            qruntime::println!("CPU{cpu}: PMULL is unavailable");
            return;
        }

        let left = (1 << 63) | 0b11;
        let right = 0b11;
        // SAFETY: This core advertises PMULL and the root task has a bound FP context.
        let product = unsafe { carryless_multiply(left, right) };
        // (x⁶³ + x + 1)(x + 1) = x⁶⁴ + x⁶³ + x² + 1.
        assert_eq!(product, (1 << 64) | (1 << 63) | 0b101);
        qruntime::println!("CPU{cpu}: PMULL {left:#018x} * {right:#018x} = {product:#034x}");
    });
}

unsafe fn carryless_multiply(left: u64, right: u64) -> u128 {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            let low: u64;
            let high: u64;
            // SAFETY: Caller has verified PMULL, both operands and product
            // are passed via registers.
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
