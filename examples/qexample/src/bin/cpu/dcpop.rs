//! Check whether user space can execute `DC CVAP` on ordinary memory.
//!
//! The test checks access to `DCPoP`. Whether data survives power loss depends on the platform's
//! persistence domain.

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::boot::HwCap;
use qsupport::boot_info;

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        let cpu = qruntime::cpuid();
        // SAFETY: Root task entry receives the kernel-delivered boot block.
        if !unsafe { boot_info() }.has_hwcap(HwCap::Dcpop) {
            qruntime::println!("CPU{cpu}: DCPOP is unavailable");
            return;
        }

        let data = 42u64;
        // SAFETY: This core has advertised DCPOP. Data resides in ordinary memory within the
        // current address space.
        unsafe { clean_to_pop(&raw const data) };
        qruntime::println!("CPU{cpu}: EL0 DC CVAP completed");
    });
}

unsafe fn clean_to_pop(data: *const u64) {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            use moana_std::moa::barrier;

            // SAFETY: Caller has verified instruction availability, and data points
            // to valid ordinary memory.
            unsafe {
                core::arch::asm!(
                    ".arch_extension ccpp",
                    "dc cvap, {address}",
                    address = in(reg) data,
                    options(nostack, preserves_flags),
                );
            }
            barrier::system_complete();
        },
        _ => {
            let _ = data;
            unreachable!()
        },
    }
}
