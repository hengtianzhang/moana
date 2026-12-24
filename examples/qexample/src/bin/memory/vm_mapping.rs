//! Install page tables, map a frame, query its physical address and unmap it.
//!
//! Use 4 KiB pages for read-only and execute-never mappings and 2 MiB blocks for Normal
//! Non-cacheable memory. Device mappings need the `fw_cfg` page. A 1 GiB block needs aligned,
//! contiguous shared RAM.

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::ptr;

use moana_std::boot::{BootMemory, BootMemoryKind};
use moana_std::cap::{self, Cap, CapRights, Error, Frame, ObjectType, VmAttributes};
use moana_std::fault::{self, Fault};
use moana_std::moa::sizes::Sizes;
use qsupport::{Setup, boot_info};

const BASE: u64 = u64::SZ_512G;

const FW_CFG: u64 = 0x0902_0000;

const CANARY: u64 = 0x1234_5678;

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        if qruntime::cpuid() == 0 {
            // SAFETY: Example of exclusive creation of a page table, Frame, and
            // BASE-starting virtual address.
            unsafe { demonstrate() };
        }
    });
}

unsafe fn demonstrate() {
    // SAFETY: The installed mapping is readable only by the root thread, and all accesses were
    // completed before removal.
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let space = Setup::vspace();
        let small = setup.object(ObjectType::Page4K, 0);
        let rw = CapRights::READ | CapRights::WRITE;
        assert!(matches!(
            cap::page_map(small, space, BASE, rw, VmAttributes::UXN),
            Err(Error::FailedLookup { .. })
        ));

        qruntime::println!("CPU0: Map RAM at virtual address {BASE:#x}");
        qruntime::println!("  No page tables: map failed. Install the tables and retry");
        // First, complete the page table from parent to child, then attach a 4 KiB frame.
        let upper = setup.object(ObjectType::PageTable, 0);
        let middle = setup.object(ObjectType::PageTable, 0);
        let lower = setup.object(ObjectType::PageTable, 0);
        let large = setup.object(ObjectType::Page2M, 0);
        cap::page_table_map(upper, space, BASE).expect("install upper table");
        cap::page_table_map(middle, space, BASE).expect("install middle table");
        cap::page_table_map(lower, space, BASE).expect("install lower table");
        cap::page_map(small, space, BASE, rw, VmAttributes::UXN).expect("map writable 4 KiB");
        let physical = cap::page_get_address(small).expect("query 4 KiB frame").value();
        assert_eq!(physical % u64::SZ_4K, 0);
        qruntime::println!("4 KiB Frame: PA {physical:#x} at VA {BASE:#x}");
        let word = BASE as *mut u64;
        word.write_volatile(CANARY);
        // Retain data, mark the same Frame as read-only and execute-disable.
        cap::page_unmap(small).expect("unmap writable frame");
        cap::page_map(small, space, BASE, CapRights::READ, VmAttributes::UXN)
            .expect("remap read-only and execute-never");
        let read = word.read_volatile();
        assert_eq!(read, CANARY);
        qruntime::println!(
            "  Remapped read-only and non-executable: read {read:#x}. Try writing and executing"
        );
        check_permissions(&mut setup);
        qruntime::println!("  Both attempts raised permission faults");

        let large_va = BASE + u64::SZ_2M;
        cap::page_map(large, space, large_va, rw, VmAttributes::NOCACHE | VmAttributes::UXN)
            .expect("map Normal Non-cacheable 2 MiB");
        let large_word =
            ptr::with_exposed_provenance_mut::<u64>(usize::try_from(large_va).unwrap());
        large_word.write_volatile(CANARY + 1);
        assert_eq!(large_word.read_volatile(), CANARY + 1);
        let physical = cap::page_get_address(large).expect("query 2 MiB frame").value();
        assert_eq!(physical % u64::SZ_2M, 0);
        qruntime::println!(
            "2 MiB Frame: PA {physical:#x} at VA {large_va:#x}, Normal Non-cacheable"
        );

        let mmio = setup
            .memory
            .iter()
            .find(|region| {
                region.kind == BootMemoryKind::Device && region.range.start.value() == FW_CFG
            })
            .expect("fw_cfg MMIO region");
        let device = boot_frame(&mut setup, mmio, ObjectType::Page4K);
        cap::page_map(device, space, BASE + u64::SZ_4K, CapRights::READ, VmAttributes::DEVICE)
            .expect("map Device frame");
        assert_eq!(cap::page_get_address(device).expect("query device").value(), FW_CFG);
        qruntime::println!("4 KiB Device mapping: fw_cfg at PA {FW_CFG:#x}");
        cap::page_unmap(device).expect("unmap device");
        cap::page_unmap(small).expect("unmap 4 KiB");
        cap::page_unmap(large).expect("unmap 2 MiB");
        // First unmap the Frame mapping, then tear down the lower-level page
        // table and retry the mapping.
        cap::page_table_unmap(lower).expect("remove lower table");
        assert!(matches!(
            cap::page_map(small, space, BASE, rw, VmAttributes::UXN),
            Err(Error::FailedLookup { .. })
        ));
        cap::page_table_unmap(middle).expect("remove middle table");

        if let Some(region) = setup.memory.iter().find(|region| {
            region.kind == BootMemoryKind::Shared
                && region.range.start.value().is_multiple_of(u64::SZ_1G)
                && region.range.end.value() - region.range.start.value() >= u64::SZ_1G
        }) {
            let huge = boot_frame(&mut setup, region, ObjectType::Page1G);
            cap::page_map(huge, space, BASE, CapRights::READ, VmAttributes::UXN)
                .expect("map 1 GiB block");
            let physical = cap::page_get_address(huge).expect("query 1 GiB frame").value();
            assert_eq!(physical % u64::SZ_1G, 0);
            assert_eq!(word.read_volatile(), 0);
            cap::page_unmap(huge).expect("unmap 1 GiB");
            qruntime::println!("1 GiB Frame: PA {physical:#x} at VA {BASE:#x}");
        } else {
            qruntime::println!("1 GiB mapping skipped: no aligned contiguous shared RAM");
        }
        cap::page_table_unmap(upper).expect("remove upper table");
        qruntime::println!("Removed Frame mappings and page tables");
    }
}

unsafe fn check_permissions(setup: &mut Setup) {
    const FSC_MASK: u64 = 0x3c;
    const FSC_PERMISSION: u64 = 0x0c;

    // SAFETY: Allow only worker threads to probe permissions, and let the root thread monitor
    // faults and halt it before entry.
    unsafe {
        let thread = setup.object(ObjectType::Tcb, 0);
        let endpoint = setup.object(ObjectType::Endpoint, 0);
        let reply = setup.object(ObjectType::Reply, 0);
        let mut config = setup.thread_config(u64::SZ_16M, 1, try_write as *const () as u64, BASE);
        cap::tcb_set_fault_endpoint(thread, endpoint).expect("set protection fault endpoint");
        setup.bind_timeslice(thread);
        setup.bind_fp(thread);
        for instruction in [false, true] {
            cap::tcb_configure(thread, &config).expect("configure protection probe");
            cap::tcb_resume(thread).expect("start protection probe");
            let (_, observed) =
                fault::recv_fault(endpoint, reply).expect("receive protection fault");
            match &observed {
                Fault::Vm { address, instruction: actual, esr, .. } => {
                    assert_eq!((*address, *actual), (BASE, instruction));
                    assert_eq!(esr & FSC_MASK, FSC_PERMISSION);
                },
                _ => panic!("expected a permission fault: {observed:?}"),
            }
            cap::tcb_suspend(thread).expect("stop protection probe");
            config.pc = try_execute as *const () as u64;
        }
    }
}

fn try_write(address: u64) -> ! {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            // SAFETY: The root thread maintains the target page mapping. Worker thread-specific
            // endpoints receive write-privilege exceptions.
            unsafe {
                core::arch::asm!("str xzr, [{target}]", target = in(reg) address, options(nostack));
            };
            panic!("write to read-only page succeeded");
        },
        _ => {
            let _ = address;
            unreachable!()
        },
    }
}

fn try_execute(address: u64) -> ! {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            // SAFETY: The root thread maintains the target page mapping and captures the privilege
            // exception triggered by the jump.
            unsafe {
                core::arch::asm!(
                    "br {target}",
                    target = in(reg) address,
                    options(noreturn),
                )
            }
        },
        _ => {
            let _ = address;
            unreachable!()
        },
    }
}

unsafe fn boot_frame(setup: &mut Setup, region: &BootMemory, object: ObjectType) -> Cap<Frame> {
    let slot = setup.slots(1);
    // SAFETY: Boot configuration reserves this memory region for the example, target slot is empty.
    unsafe { cap::untyped_retype(Cap::from(region.slot), object, 0, &setup.root, slot, 1, 0) }
        .expect("retype boot frame");
    Cap::from(slot)
}
