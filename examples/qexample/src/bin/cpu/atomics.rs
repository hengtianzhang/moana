//! 演示 `AArch64` 的 LSE 原子指令扩展，使用 `LDADDAL` 累加并取得旧值。
//!
//! 从启动信息查询 `HwCap::Atomics`。未通告 LSE 时，使用 `AtomicU64::fetch_add` 完成累加。

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::sync::atomic::{AtomicU64, Ordering};

use moana_std::boot::HwCap;
use qsupport::boot_info;

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        let cpu = qruntime::cpuid();
        // SAFETY: 本示例的根任务入口接收内核交付的启动块。
        let has_lse = unsafe { boot_info() }.has_hwcap(HwCap::Atomics);
        let value = AtomicU64::new(11);
        let previous = if has_lse {
            // SAFETY: 本核已通告 LSE，操作数指向对齐的原子值。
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
            // SAFETY: 调用者已核验 LSE，AtomicU64 提供有效且对齐的地址。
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
