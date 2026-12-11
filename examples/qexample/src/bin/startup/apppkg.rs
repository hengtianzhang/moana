//! 从启动信息取得 `app.pkg` 的范围，将它映射为只读。
//!
//! 本例用 CPIO `newc` 解析包，列出文件并打印 `message.txt` 的内容。
//! 样本来自 `assets/apppkg/message.txt`。
//! 运行配置可省略应用包，以观察启动信息中的空范围。

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::{ptr, slice, str};

use moana_std::boot::{BootMemory, BootMemoryKind, InitialCap, RootBootInfo, bootarg};
use moana_std::cap::{self, Cap, CapPath, CapRights, ObjectType, VmAttributes};
use moana_std::moa::cpio::CpioArchive;
use moana_std::moa::sizes::Sizes;

const PAGE_SIZE: usize = usize::SZ_4K;

#[moana_std::main]
fn main() {
    // SAFETY: 根任务的启动参数指向内核提供的 RootBootInfo。
    let info = unsafe { &*ptr::with_exposed_provenance::<RootBootInfo>(bootarg()) };
    let package = &info.app_package;
    let bytes = if package.is_empty() { &[] } else { map_package(info) };

    qruntime::print_in_cpu_order(|| {
        qruntime::println!("CPU{}  App package", qruntime::cpuid());
        if bytes.is_empty() {
            qruntime::println!("    No app.pkg");
        } else {
            let start = package.start.value();
            let end = package.end.value();
            qruntime::println!("    Physical  [{start:#x}, {end:#x})");
            qruntime::println!(
                "    Read-only at {:#x}  ({} bytes)",
                bytes.as_ptr().addr(),
                bytes.len()
            );
            print_files(bytes);
        }
        qruntime::println!();
    });
}

fn map_package(info: &RootBootInfo) -> &[u8] {
    let package = &info.app_package;
    let table = ptr::from_ref(info).addr() + info.memory.offset as usize;
    // SAFETY: 内核提供的描述符指向根任务启动信息的 BootMemory 尾表。
    let memory: &[BootMemory] = unsafe {
        slice::from_raw_parts(ptr::with_exposed_provenance(table), info.memory.count as usize)
    };
    let shared = memory
        .iter()
        .find(|region| {
            region.kind == BootMemoryKind::Shared
                && region.range.start <= package.start
                && package.end <= region.range.end
        })
        .expect("app.pkg requires a shared Untyped covering the package");
    let cnode = CapPath { root: Cap::from(InitialCap::RootCNode.value()), index: 0, depth: 0 };
    let vspace = Cap::from(InitialCap::RootVSpace.value());
    let source = Cap::from(shared.slot);
    let mut slot = qruntime::first_free_slot();
    let size = usize::try_from(package.end.value() - package.start.value())
        .expect("app.pkg exceeds the address space");
    // 从 IPC buffer 的下一页开始，复用低地址已有的页表。
    let base = info.ipc_buffer.addr() + PAGE_SIZE;
    assert!(size <= usize::SZ_2M - base, "app.pkg exceeds the example mapping window");
    let pages = size.div_ceil(PAGE_SIZE);

    // SAFETY: 本核独占本包的 Untyped 能力和空槽。各根任务只读共享的包页。
    unsafe {
        let prefix = package.start.value() - shared.range.start.value();
        if prefix != 0 {
            cap::untyped_retype(source, ObjectType::Untyped, prefix, &cnode, slot, 1, 0)
                .expect("skip shared RAM before app.pkg");
            slot += 1;
        }
        cap::untyped_retype(source, ObjectType::Page4K, 0, &cnode, slot, pages as u64, 0)
            .expect("retype app.pkg frames");
        for page in 0..pages {
            cap::page_map(
                Cap::from(slot + page as u64),
                vspace,
                (base + page * PAGE_SIZE) as u64,
                CapRights::READ,
                VmAttributes::UXN,
            )
            .expect("map app.pkg frame");
        }
        slice::from_raw_parts(ptr::with_exposed_provenance(base), size)
    }
}

fn print_files(bytes: &[u8]) {
    for entry in CpioArchive::new(bytes).entries() {
        let entry = entry.expect("read app.pkg CPIO entry");
        if entry.is_file() {
            let name = str::from_utf8(entry.name).expect("UTF-8 file name");
            qruntime::println!("    {name}  ({} bytes)", entry.data.len());
            if let Ok(text) = str::from_utf8(entry.data) {
                for line in text.lines() {
                    qruntime::println!("      {line}");
                }
            }
        }
    }
}
