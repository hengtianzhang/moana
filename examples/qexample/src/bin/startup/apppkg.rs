//! Map `app.pkg` read-only and list the files in its CPIO `newc` archive.
//!
//! Print `message.txt` from `assets/apppkg/message.txt`. Omit the package to see an
//! empty range in the boot log.

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::{ptr, slice, str};

use moana_std::boot::{BootMemoryKind, InitialCap, RootBootInfo};
use moana_std::cap::{self, Cap, CapPath, CapRights, ObjectType, VmAttributes};
use moana_std::moa::cpio::CpioArchive;
use moana_std::moa::sizes::Sizes;
use qsupport::boot_info;

const PAGE_SIZE: usize = usize::SZ_4K;

#[moana_std::main]
fn main() {
    // SAFETY: The startup parameters for the root task point to
    // RootBootInfo provided by the kernel.
    let info = unsafe { boot_info() };
    let package = &info.app_package;

    qruntime::print_in_cpu_order(|| {
        qruntime::println!("CPU{}  Read the boot-time application package", qruntime::cpuid());
        if package.is_empty() {
            qruntime::println!("    BootInfo lists no app.pkg");
        } else {
            let start = package.start.value();
            let end = package.end.value();
            qruntime::println!("    BootInfo: app.pkg is at physical [{start:#x}, {end:#x})");
            let bytes = map_package(info);
            qruntime::println!(
                "    Mapped read-only at virtual {:#x} ({} bytes)",
                bytes.as_ptr().addr(),
                bytes.len()
            );
            qruntime::println!("    CPIO files");
            print_files(bytes);
        }
        qruntime::println!();
    });
}

fn map_package(info: &RootBootInfo) -> &[u8] {
    let package = &info.app_package;
    // SAFETY: The kernel-provided descriptors point to the BootMemory trailing table containing
    // root task startup information.
    let memory = unsafe { info.memory() };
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
    // Starting from the next page of the IPC buffer, reuse the existing page
    // table from low addresses.
    let base = info.ipc_buffer.addr() + PAGE_SIZE;
    assert!(size <= usize::SZ_2M - base, "app.pkg exceeds the example mapping window");
    let pages = size.div_ceil(PAGE_SIZE);

    // SAFETY: This core exclusively owns the package's Untyped capability and empty slot. All root
    // tasks only read the shared package pages.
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
            qruntime::println!("      {name} ({} bytes)", entry.data.len());
            if let Ok(text) = str::from_utf8(entry.data) {
                for line in text.lines() {
                    qruntime::println!("        {line}");
                }
            }
        }
    }
}
