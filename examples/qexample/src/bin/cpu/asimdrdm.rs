//! 演示 `SQRDMLAH` 的定点舍入、倍乘累加和饱和。

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::boot::HwCap;
use qsupport::boot_info;

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        let cpu = qruntime::cpuid();
        // SAFETY: 根任务入口接收内核交付的启动块。
        if !unsafe { boot_info() }.has_hwcap(HwCap::Asimdrdm) {
            qruntime::println!("CPU{cpu}: ASIMDRDM is unavailable");
            return;
        }

        let accumulators = [1000, -1000, 30_000, 7];
        let left = [16_384, -16_384, 16_384, 1];
        let right = [16_384; 4];
        // SAFETY: 本核已通告 ASIMDRDM，根任务已绑定 FP 上下文。
        let result = unsafe { multiply_accumulate(accumulators, left, right) };
        assert_eq!(result, [9192, -9192, i16::MAX, 8]);
        qruntime::println!("CPU{cpu}: SQRDMLAH result {result:?}");
    });
}

unsafe fn multiply_accumulate(
    mut accumulators: [i16; 4],
    left: [i16; 4],
    right: [i16; 4],
) -> [i16; 4] {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            // SAFETY: 调用者已核验 ASIMDRDM，三个指针各覆盖一个四元素数组。
            unsafe {
                core::arch::asm!(
                    ".arch_extension rdm",
                    "ldr d0, [{accumulators}]",
                    "ldr d1, [{left}]",
                    "ldr d2, [{right}]",
                    "sqrdmlah v0.4h, v1.4h, v2.4h",
                    "str d0, [{accumulators}]",
                    accumulators = in(reg) accumulators.as_mut_ptr(),
                    left = in(reg) left.as_ptr(),
                    right = in(reg) right.as_ptr(),
                    out("v0") _,
                    out("v1") _,
                    out("v2") _,
                    options(nostack, preserves_flags),
                );
            }
            accumulators
        },
        _ => {
            let _ = (&mut accumulators, left, right);
            unreachable!()
        },
    }
}
