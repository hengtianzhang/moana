//! Add two vectors of four half-precision values.
//!
//! Check `HwCap::Asimdhp` before executing `FADD Vd.4H`.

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
        if !unsafe { boot_info() }.has_hwcap(HwCap::Asimdhp) {
            qruntime::println!("CPU{cpu}: vector FP16 is unavailable");
            return;
        }

        let left = [0x3c00, 0x4000, 0x4200, 0x4400]; // [1, 2, 3, 4]
        let right = [0x3800, 0x3c00, 0xbc00, 0x4000]; // [0.5, 1, -1, 2]
        // SAFETY: This core advertises ASIMDHP and the root task has a bound FP context.
        let sums = unsafe { add_half_vectors(left, right) };
        assert_eq!(sums, [0x3e00, 0x4200, 0x4000, 0x4600]);
        qruntime::println!("CPU{cpu}: vector FP16 [1, 2, 3, 4] + [0.5, 1, -1, 2] = [1.5, 3, 2, 6]");
    });
}

/// Each vector element uses the bit representation of IEEE 754 binary16.
unsafe fn add_half_vectors(left: [u16; 4], right: [u16; 4]) -> [u16; 4] {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            let mut sums = [0; 4];
            // SAFETY: Caller has confirmed FP16 vector is available, with pointers pointing to
            // arrays of four elements.
            unsafe {
                core::arch::asm!(
                    ".arch_extension fp16",
                    "ldr d0, [{left}]",
                    "ldr d1, [{right}]",
                    "fadd v0.4h, v0.4h, v1.4h",
                    "str d0, [{sums}]",
                    left = in(reg) left.as_ptr(),
                    right = in(reg) right.as_ptr(),
                    sums = in(reg) sums.as_mut_ptr(),
                    out("v0") _,
                    out("v1") _,
                    options(nostack, preserves_flags),
                );
            }
            sums
        },
        _ => {
            let _ = (left, right);
            unreachable!()
        },
    }
}
