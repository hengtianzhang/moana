//! 演示 `SDOT` 对两组有符号字节做点积。

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::boot::HwCap;
use qsupport::boot_info;

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        let cpu = qruntime::cpuid();
        // SAFETY: 根任务入口接收内核交付的启动块。
        if !unsafe { boot_info() }.has_hwcap(HwCap::Asimddp) {
            qruntime::println!("CPU{cpu}: ASIMDDP is unavailable");
            return;
        }

        let left = [1, 2, 3, 4, -1, -2, -3, -4];
        let right = [2, 3, 4, 5, 1, 2, 3, 4];
        // SAFETY: 本核已通告 ASIMDDP，根任务已绑定 FP 上下文。
        let result = unsafe { dot_products(left, right) };
        assert_eq!(result, [40, -30]);
        qruntime::println!("CPU{cpu}: SDOT result {result:?}");
    });
}

unsafe fn dot_products(left: [i8; 8], right: [i8; 8]) -> [i32; 2] {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            let mut result = [0; 2];
            // SAFETY: 调用者已核验 ASIMDDP，三个指针各覆盖一个八字节数组。
            unsafe {
                core::arch::asm!(
                    ".arch_extension dotprod",
                    "movi v0.2s, #0",
                    "ldr d1, [{left}]",
                    "ldr d2, [{right}]",
                    "sdot v0.2s, v1.8b, v2.8b",
                    "str d0, [{result}]",
                    left = in(reg) left.as_ptr(),
                    right = in(reg) right.as_ptr(),
                    result = in(reg) result.as_mut_ptr(),
                    out("v0") _,
                    out("v1") _,
                    out("v2") _,
                    options(nostack, preserves_flags),
                );
            }
            result
        },
        _ => {
            let _ = (left, right);
            unreachable!()
        },
    }
}
