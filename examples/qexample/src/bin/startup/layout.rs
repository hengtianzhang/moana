//! 演示通过 `moana_std::section` 查询用户镜像的链接边界。
//!
//! 每行显示一个节的虚拟起止地址和字节数，包含 TLS 模板的两部分。

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::section;

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        // 按链接顺序输出虚拟地址，结束地址采用开区间。
        qruntime::println!("CPU{}: User image sections in virtual memory", qruntime::cpuid());
        qruntime::println!(
            "    {:<8} {:>18}  {:>18}  {:>8}",
            "Section",
            "Start (VA)",
            "End (exclusive)",
            "Bytes",
        );
        print_section(".text", section::text_start(), section::text_end());
        print_section(".rodata", section::rodata_start(), section::rodata_end());
        print_section(".tdata", section::tdata_start(), section::tdata_end());
        print_section(".tbss", section::tbss_start(), section::tbss_end());
        print_section(".data", section::data_start(), section::data_end());
        print_section(".bss", section::bss_start(), section::bss_end());
        qruntime::println!();
    });
}

fn print_section(name: &str, start: usize, end: usize) {
    qruntime::println!("    {name:<8} {start:#018x}  {end:#018x}  {:>8}", end - start);
}
