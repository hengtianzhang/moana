//! 演示 `LDAPR` 的 `RCpc` 获取加载。

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::sync::atomic::AtomicU32;

use moana_std::boot::HwCap;
use qsupport::boot_info;

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        let cpu = qruntime::cpuid();
        // SAFETY: 根任务入口接收内核交付的启动块。
        if !unsafe { boot_info() }.has_hwcap(HwCap::Lrcpc) {
            qruntime::println!("CPU{cpu}: LRCPC is unavailable");
            return;
        }

        let word = AtomicU32::new(42);
        // SAFETY: 本核已通告 LRCPC，word 是有效且自然对齐的原子字。
        let value = unsafe { load_rcpc(&word) };
        assert_eq!(value, 42);
        qruntime::println!("CPU{cpu}: LDAPR loaded {value}");
    });
}

unsafe fn load_rcpc(word: &AtomicU32) -> u32 {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            let value: u32;
            // SAFETY: 调用者已核验 LRCPC，输入指针指向有效的原子字。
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
