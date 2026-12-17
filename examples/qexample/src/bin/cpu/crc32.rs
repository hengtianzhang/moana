//! 演示 `AArch64` 的 CRC32 指令扩展，计算 IEEE CRC32 和 Castagnoli CRC32C。
//!
//! 从启动信息查询 `HwCap::Crc32`。收到通告后逐字节执行 CRC 指令，并校验计算结果。

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::boot::HwCap;
use qsupport::boot_info;

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        let cpu = qruntime::cpuid();
        // SAFETY: 本示例的根任务入口接收内核交付的启动块。
        if !unsafe { boot_info() }.has_hwcap(HwCap::Crc32) {
            qruntime::println!("CPU{cpu}: CRC32 is unavailable");
            return;
        }
        let data = b"123456789";
        // SAFETY: 本核已通告 CRC32，包含两种多项式的指令。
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
