//! Run a minimal Moana root task in QEMU.
//!
//! Each core outputs its logical core ID via `qruntime::println!`. After the root task returns, the
//! runtime flushes the serial port and shuts down the virtual machine.

#![no_std]
#![cfg_attr(not(test), no_main)]

#[moana_std::main]
fn main() {
    let cpu = qruntime::cpuid();
    qruntime::println!("CPU{cpu}: Hello, Moana!");
}
