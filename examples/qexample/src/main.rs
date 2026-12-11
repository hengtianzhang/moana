//! 演示最小的 QEMU 根任务。
//!
//! 各核通过 `qruntime::println!` 输出自己的逻辑核号。
//! 根任务返回后，运行时刷完串口并关闭虚拟机。

#![no_std]
#![cfg_attr(not(test), no_main)]

#[moana_std::main]
fn main() {
    let cpu = qruntime::cpuid();
    qruntime::println!("CPU{cpu}: Hello, Moana!");
}
