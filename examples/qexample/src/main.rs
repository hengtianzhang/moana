//! 在 QEMU 的 PL011 串口输出一行，然后关闭虚拟机。

#![no_std]
#![cfg_attr(not(test), no_main)]

#[moana_std::main]
fn main() {
    let cpu = qruntime::cpuid();
    qruntime::println!("CPU{cpu}: Hello, Moana!");
}
