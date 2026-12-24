//! Inspect the user image with `moana_std::section`.
//!
//! Print each section's virtual address range and size in bytes, including both
//! parts of the TLS template.

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::section;

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        // Output virtual addresses in link order, with end addresses using a half-open interval.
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
