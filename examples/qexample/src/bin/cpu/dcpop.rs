//! 演示用户态查询 `DCPoP` 并直接执行 `DC CVAP`。
//!
//! 示例在普通内存上检验指令访问权限。掉电后的数据保留由平台持久化域决定。

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::boot::HwCap;
use qsupport::boot_info;

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        let cpu = qruntime::cpuid();
        // SAFETY: 根任务入口接收内核交付的启动块。
        if !unsafe { boot_info() }.has_hwcap(HwCap::Dcpop) {
            qruntime::println!("CPU{cpu}: DCPOP is unavailable");
            return;
        }

        let data = 42u64;
        // SAFETY: 本核已通告 DCPOP，data 位于当前地址空间的普通内存中。
        unsafe { clean_to_pop(&raw const data) };
        qruntime::println!("CPU{cpu}: EL0 DC CVAP completed");
    });
}

unsafe fn clean_to_pop(data: *const u64) {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            use moana_std::moa::barrier;

            // SAFETY: 调用方已核验指令可用，data 指向有效的普通内存。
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
