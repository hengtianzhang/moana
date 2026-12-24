//! Replace a 2 MiB page table subtree at the same virtual address.
//!
//! Read and write the original mapping, replace the subtree and check that both ends of the range
//! now return data from the new pages.

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::ptr;

use moana_std::cap::{self, CapRights, ObjectType, VmAttributes};
use moana_std::moa::sizes::Sizes;
use qsupport::{Setup, boot_info};

const BASE: u64 = u64::SZ_512G;
const SCRATCH: u64 = BASE + u64::SZ_2M;
const ADDRESSES: [u64; 2] = [BASE, SCRATCH - u64::SZ_4K];

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        // SAFETY: Each per-core root task exclusively owns its own example virtual
        // address, frame, and page table.
        unsafe { demonstrate() };
    });
}

unsafe fn demonstrate() {
    // SAFETY: Root task boot block is valid. Example exclusively claims a new slot and installs a
    // mapping in the empty high-user address region.
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let space = Setup::vspace();
        for _ in 0..2 {
            let table = setup.object(ObjectType::PageTable, 0);
            cap::page_table_map(table, space, BASE).expect("install parent table");
        }
        let subtree = setup.object(ObjectType::PageTable, 0);
        cap::page_table_map(subtree, space, BASE).expect("install 2 MiB subtree");
        for (address, value) in ADDRESSES.into_iter().zip([17_u64, 23]) {
            let frame = setup.object(ObjectType::Page4K, 0);
            cap::page_map(
                frame,
                space,
                address,
                CapRights::READ | CapRights::WRITE,
                VmAttributes::UXN,
            )
            .expect("map original page");
            let word = ptr::with_exposed_provenance_mut::<u64>(usize::try_from(address).unwrap());
            word.write_volatile(value);
            assert_eq!(word.read_volatile(), value);
        }

        let replacements = [37_u64, 43].map(|value| {
            let frame = setup.page(SCRATCH);
            let word = ptr::with_exposed_provenance_mut::<u64>(usize::try_from(SCRATCH).unwrap());
            word.write_volatile(value);
            cap::page_unmap(frame).expect("unmap scratch alias");
            frame
        });
        cap::page_table_unmap(subtree).expect("detach 2 MiB subtree");
        let subtree = setup.object(ObjectType::PageTable, 0);
        cap::page_table_map(subtree, space, BASE).expect("install replacement subtree");
        for ((address, frame), expected) in ADDRESSES.into_iter().zip(replacements).zip([37, 43]) {
            cap::page_map(frame, space, address, CapRights::READ, VmAttributes::UXN)
                .expect("map replacement page");
            let word = ptr::with_exposed_provenance::<u64>(usize::try_from(address).unwrap());
            assert_eq!(word.read_volatile(), expected);
        }
    }
    qruntime::println!(
        "CPU{}: Remapped both ends of a 2 MiB subtree, read 37 and 43",
        qruntime::cpuid()
    );
}
