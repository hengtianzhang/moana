//! 演示读取内核交给每核根任务的 `RootBootInfo`。
//!
//! 输出启动地址、CPU 特性、初始能力和空槽范围。
//! 通过尾表列出可派生对象的内存区间，以及内核转交的 SPI。

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::{fmt, ptr};

use moana_std::boot::{BootMemory, BootMemoryKind, HwCap, InitialCap, RootBootInfo, bootarg};

#[moana_std::main]
fn main() {
    // SAFETY: 根任务的启动参数指向内核提供的 RootBootInfo 和尾表。
    let info = unsafe { &*(bootarg() as *const RootBootInfo) };
    // SAFETY: 内核提供的启动尾表与头部在本程序运行期间有效。
    let (memory, spi_intids) = unsafe { (info.memory(), info.spi_intids()) };
    qruntime::print_in_cpu_order(|| print_bootinfo(info, memory, spi_intids));
}

fn print_bootinfo(info: &RootBootInfo, memory: &[BootMemory], spi_intids: &[u16]) {
    line(format_args!("CPU{}  Root task boot information supplied by the kernel", info.cpuid));
    print_startup(info);
    print_caps(info);
    print_memory(memory);
    print_spis(spi_intids);
    qruntime::println!();
}

fn print_startup(info: &RootBootInfo) {
    let address = ptr::from_ref(info).addr();
    line(format_args!("  Startup"));
    line(format_args!("    {:<16} {address:#018x}", "BootInfo"));
    line(format_args!("    {:<16} {}", "CPUs", info.cpu_count));
    line(format_args!("    {:<16} {}", "Domains", info.domain_count));
    let ipc = info.ipc_buffer.addr();
    line(format_args!("    {:<16} {ipc:#018x}", "IPC buffer VA"));
    line(format_args!("    {:<16} {:#018x}", "Stack base VA", info.stack_base));
    line(format_args!("    {:<16} {} bytes", "DMA alignment", info.dma_cache_alignment));
    if info.app_package.is_empty() {
        line(format_args!("    {:<16} none", "App package"));
    } else {
        line(format_args!(
            "    {:<16} [{:#014x}, {:#014x})",
            "App package",
            info.app_package.start.value(),
            info.app_package.end.value(),
        ));
    }
    let [first, second, third] = &info.hwcap;
    line(format_args!("    {:<16} {first:#x}  {second:#x}  {third:#x}", "HWCAP"));
    let [base, extended] = &info.pmu_events;
    line(format_args!("    {:<16} {base:#018x}  {extended:#018x}", "PMU events"));
    line(format_args!(
        "    {:<16} FP={}  ASIMD={}  CRC32={}  Atomics={}",
        "CPU features",
        info.has_hwcap(HwCap::Fp),
        info.has_hwcap(HwCap::Asimd),
        info.has_hwcap(HwCap::Crc32),
        info.has_hwcap(HwCap::Atomics),
    ));
}

fn print_caps(info: &RootBootInfo) {
    qruntime::println!();
    // 表里的启动空槽与当前空槽对照，可看出 qruntime 已占用的范围。
    let slot_limit = 1u64 << info.cnode_radix;
    line(format_args!("  Capabilities  (CNode radix {}, {slot_limit} slots)", info.cnode_radix));
    line(format_args!("    {:>4}  Object", "Slot"));
    for cap in InitialCap::ALL {
        line(format_args!("    {:>4}  {cap:?}", cap.value()));
    }
    qruntime::println!();
    line(format_args!("    {:<20} {:>7} {:>16}", "Slot range", "Start", "End (exclusive)"));
    for (name, slots) in [
        ("Image frames", &info.image_frames),
        ("Stack frames", &info.stack_frames),
        ("Page tables", &info.page_tables),
    ] {
        line(format_args!("    {name:<20} {:>7} {:>16}", slots.start, slots.end));
    }
    line(format_args!("    {:<20} {:>7} {slot_limit:>16}", "Free at boot", info.first_free_slot));
    line(format_args!(
        "    {:<20} {:>7} {slot_limit:>16}",
        "Free after qruntime",
        qruntime::first_free_slot()
    ));
}

fn print_memory(memory: &[BootMemory]) {
    qruntime::println!();
    line(format_args!("  Physical memory grants ({} regions)", memory.len()));
    line(format_args!(
        "    {:<8} {:<14}  {:<15}  {:>12}  {:>7}",
        "Type", "Start", "End (exclusive)", "Bytes", "Cap slot"
    ));
    for region in memory {
        let kind = match region.kind {
            BootMemoryKind::Private => "Private",
            BootMemoryKind::Shared => "Shared",
            BootMemoryKind::Device => "Device",
        };
        let start = region.range.start.value();
        let end = region.range.end.value();
        let bytes = end - start;
        line(format_args!(
            "    {kind:<8} {start:#014x}  {end:#014x}   {bytes:>12}  {:>7}",
            region.slot
        ));
    }
}

fn print_spis(spi_intids: &[u16]) {
    qruntime::println!();
    line(format_args!("  SPI interrupts  ({} routed)", spi_intids.len()));
    if spi_intids.is_empty() {
        line(format_args!("    none"));
    }
    for ids in spi_intids.chunks(8) {
        line(format_args!("    INTIDs {ids:?}"));
    }
}

fn line(args: fmt::Arguments<'_>) {
    qruntime::println!("{args}");
    qruntime::flush();
}
