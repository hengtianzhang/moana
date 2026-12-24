//! Verify IEEE CRC32 and Castagnoli CRC32C.
//!
//! If the core advertises `HwCap::Crc32`, process the input one byte at a time with CRC
//! instructions and check both results.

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
        if !unsafe { boot_info() }.has_hwcap(HwCap::Crc32) {
            qruntime::println!("CPU{cpu}: CRC32 is unavailable");
            return;
        }
        let data = b"123456789";
        // SAFETY: This core has advertised CRC32, including instructions for two polynomials.
        let (crc32, crc32c) = unsafe { checksums(data) };
        assert_eq!(crc32, 0xcbf4_3926);
        assert_eq!(crc32c, 0xe306_9283);
        qruntime::println!("CPU{cpu}: CRC32={crc32:#010x}, CRC32C={crc32c:#010x} for 123456789");
    });
}

#[cfg_attr(
    all(target_arch = "aarch64", target_os = "none", target_abi = ""),
    target_feature(enable = "crc")
)]
unsafe fn checksums(data: &[u8]) -> (u32, u32) {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            use core::arch::aarch64::{__crc32b, __crc32cb};

            let mut crc32 = u32::MAX;
            let mut crc32c = u32::MAX;
            for &byte in data {
                crc32 = __crc32b(crc32, byte);
                crc32c = __crc32cb(crc32c, byte);
            }
            (!crc32, !crc32c)
        },
        _ => {
            let _ = data;
            unreachable!()
        },
    }
}
