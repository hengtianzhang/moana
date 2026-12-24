//! Fetch and add with the LSE instruction `LDADDAL`.
//!
//! If the core lacks `HwCap::Atomics`, use `AtomicU64::fetch_add` instead. Both
//! return the previous value.

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::sync::atomic::{AtomicU64, Ordering};

use moana_std::boot::HwCap;
use qsupport::boot_info;

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        let cpu = qruntime::cpuid();
        // SAFETY: The root task entry in this example receives the boot
        // block delivered by the kernel.
        let has_lse = unsafe { boot_info() }.has_hwcap(HwCap::Atomics);
        let value = AtomicU64::new(11);
        let previous = if has_lse {
            // SAFETY: This core has advertised LSE. The operand points to an aligned atomic value.
            unsafe { lse_fetch_add(&value, 7) }
        } else {
            value.fetch_add(7, Ordering::AcqRel)
        };
        let current = value.load(Ordering::Acquire);
        assert_eq!((previous, current), (11, 18));
        let operation = if has_lse { "LDADDAL" } else { "baseline atomic add" };
        qruntime::println!("CPU{cpu}: {operation} added 7, previous={previous}, current={current}");
    });
}

unsafe fn lse_fetch_add(value: &AtomicU64, amount: u64) -> u64 {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            let previous: u64;
            // SAFETY: Caller has verified LSE. AtomicU64 provides a valid and aligned address.
            unsafe {
                core::arch::asm!(
                    ".arch_extension lse",
                    "ldaddal {amount}, {previous}, [{address}]",
                    amount = in(reg) amount,
                    address = in(reg) value.as_ptr(),
                    previous = out(reg) previous,
                    options(nostack, preserves_flags),
                );
            }
            previous
        },
        _ => {
            let _ = (value, amount);
            unreachable!()
        },
    }
}
