//! Compute a dot product of two signed byte vectors with `SDOT`.

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::boot::HwCap;
use qsupport::boot_info;

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        let cpu = qruntime::cpuid();
        // SAFETY: Root task entry receives the kernel-delivered boot block.
        if !unsafe { boot_info() }.has_hwcap(HwCap::Asimddp) {
            qruntime::println!("CPU{cpu}: ASIMDDP is unavailable");
            return;
        }

        let left = [1, 2, 3, 4, -1, -2, -3, -4];
        let right = [2, 3, 4, 5, 1, 2, 3, 4];
        // SAFETY: This core advertises ASIMDDP and the root task has a bound FP context.
        let result = unsafe { dot_products(left, right) };
        assert_eq!(result, [40, -30]);
        qruntime::println!("CPU{cpu}: SDOT result {result:?}");
    });
}

unsafe fn dot_products(left: [i8; 8], right: [i8; 8]) -> [i32; 2] {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            let mut result = [0; 2];
            // SAFETY: The caller verified ASIMDDP support. Each of the three pointers covers an
            // eight-byte array.
            unsafe {
                core::arch::asm!(
                    ".arch_extension dotprod",
                    "movi v0.2s, #0",
                    "ldr d1, [{left}]",
                    "ldr d2, [{right}]",
                    "sdot v0.2s, v1.8b, v2.8b",
                    "str d0, [{result}]",
                    left = in(reg) left.as_ptr(),
                    right = in(reg) right.as_ptr(),
                    result = in(reg) result.as_mut_ptr(),
                    out("v0") _,
                    out("v1") _,
                    out("v2") _,
                    options(nostack, preserves_flags),
                );
            }
            result
        },
        _ => {
            let _ = (left, right);
            unreachable!()
        },
    }
}
