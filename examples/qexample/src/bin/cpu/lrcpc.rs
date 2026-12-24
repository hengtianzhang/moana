//! Perform an `RCpc` acquire load with `LDAPR`.

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::sync::atomic::AtomicU32;

use moana_std::boot::HwCap;
use qsupport::boot_info;

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        let cpu = qruntime::cpuid();
        // SAFETY: Root task entry receives the kernel-delivered boot block.
        if !unsafe { boot_info() }.has_hwcap(HwCap::Lrcpc) {
            qruntime::println!("CPU{cpu}: LRCPC is unavailable");
            return;
        }

        let word = AtomicU32::new(42);
        // SAFETY: This core has advertised LRCPC, word is valid and naturally
        // aligned to an atomic word.
        let value = unsafe { load_rcpc(&word) };
        assert_eq!(value, 42);
        qruntime::println!("CPU{cpu}: LDAPR loaded {value}");
    });
}

unsafe fn load_rcpc(word: &AtomicU32) -> u32 {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            let value: u32;
            // SAFETY: Caller has verified LRCPC, and the input pointer
            // points to a valid atomic word.
            unsafe {
                core::arch::asm!(
                    ".arch_extension rcpc",
                    "ldapr {value:w}, [{word}]",
                    word = in(reg) word.as_ptr(),
                    value = lateout(reg) value,
                    options(nostack, preserves_flags),
                );
            }
            value
        },
        _ => {
            let _ = word;
            unreachable!()
        },
    }
}
