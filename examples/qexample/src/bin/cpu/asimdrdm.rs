//! Use `SQRDMLAH` for saturating, rounding, doubling multiply-add on fixed-point values.

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::boot::HwCap;
use qsupport::boot_info;

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        let cpu = qruntime::cpuid();
        // SAFETY: Root task entry receives the kernel-delivered boot block.
        if !unsafe { boot_info() }.has_hwcap(HwCap::Asimdrdm) {
            qruntime::println!("CPU{cpu}: ASIMDRDM is unavailable");
            return;
        }

        let accumulators = [1000, -1000, 30_000, 7];
        let left = [16_384, -16_384, 16_384, 1];
        let right = [16_384; 4];
        // SAFETY: This core advertises ASIMDRDM and the root task has a bound FP context.
        let result = unsafe { multiply_accumulate(accumulators, left, right) };
        assert_eq!(result, [9192, -9192, i16::MAX, 8]);
        qruntime::println!("CPU{cpu}: SQRDMLAH result {result:?}");
    });
}

unsafe fn multiply_accumulate(
    mut accumulators: [i16; 4],
    left: [i16; 4],
    right: [i16; 4],
) -> [i16; 4] {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            // SAFETY: The caller has verified ASIMDRDM. Each of the three pointers covers a
            // four-element array.
            unsafe {
                core::arch::asm!(
                    ".arch_extension rdm",
                    "ldr d0, [{accumulators}]",
                    "ldr d1, [{left}]",
                    "ldr d2, [{right}]",
                    "sqrdmlah v0.4h, v1.4h, v2.4h",
                    "str d0, [{accumulators}]",
                    accumulators = in(reg) accumulators.as_mut_ptr(),
                    left = in(reg) left.as_ptr(),
                    right = in(reg) right.as_ptr(),
                    out("v0") _,
                    out("v1") _,
                    out("v2") _,
                    options(nostack, preserves_flags),
                );
            }
            accumulators
        },
        _ => {
            let _ = (&mut accumulators, left, right);
            unreachable!()
        },
    }
}
