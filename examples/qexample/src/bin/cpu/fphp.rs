//! Add two half-precision scalars and check the result.
//!
//! Check `HwCap::Fphp` before executing `FADD H`.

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
        if !unsafe { boot_info() }.has_hwcap(HwCap::Fphp) {
            qruntime::println!("CPU{cpu}: scalar FP16 is unavailable");
            return;
        }

        let left = 0x3e00; // 1.5
        let right = 0x4080; // 2.25
        // SAFETY: This core advertises FPHP and the root task has a bound FP context.
        let sum = unsafe { add_half(left, right) };
        assert_eq!(sum, 0x4380);
        qruntime::println!("CPU{cpu}: scalar FP16 1.5 + 2.25 = 3.75 ({sum:#06x})");
    });
}

/// Both operands and the result use the bit representation of IEEE 754 binary16.
unsafe fn add_half(left: u32, right: u32) -> u32 {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            let sum: u32;
            // SAFETY: Caller has confirmed scalar FP16 is available. The instruction uses only the
            // declared registers.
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
