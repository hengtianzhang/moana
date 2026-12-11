//! 从三类启动 Untyped 派生对象，核对批次的结束游标和物理地址。
//! 启动配置为 CPU0 提供一段 64 KiB 的共享 RAM 和 QEMU `fw_cfg` 的设备页。

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::boot::BootMemoryKind;
use moana_std::cap::{self, Cap, Error, ObjectType, Untyped};
use moana_std::moa::sizes::Sizes;
use qsupport::{Setup, boot_info};

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        if qruntime::cpuid() == 0 {
            // SAFETY: CPU0 根线程独占 Untyped、目标能力槽和 IPC buffer。
            unsafe {
                let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
                private(&mut setup);
                restricted(&mut setup, BootMemoryKind::Shared, u64::SZ_64K);
                restricted(&mut setup, BootMemoryKind::Device, 0x0902_0000);
            }
            qruntime::println!("untyped: PASS");
        }
    });
}

unsafe fn private(setup: &mut Setup) {
    // SAFETY: 新能力和全部子对象由本核根线程独占。
    unsafe {
        let child: Cap<Untyped> = setup.object(ObjectType::Untyped, u64::SZ_64K);
        let notification = setup.slots(1);
        let first = setup.slots(2);
        let second = setup.slots(1);
        let retype = |kind, slot, count, alignment| {
            cap::untyped_retype(child, kind, 0, &setup.root, slot, count, alignment)
                .expect("retype private child")
        };
        let small = retype(ObjectType::Notification, notification, 1, 0);
        assert!((1..u64::SZ_4K).contains(&small));
        let aligned = retype(ObjectType::Page4K, first, 2, u64::SZ_16K);
        let next = retype(ObjectType::Page4K, second, 1, 0);
        let first_pa = cap::page_get_address(Cap::from(first)).expect("first frame").value();
        let next_pa = cap::page_get_address(Cap::from(first + 1)).expect("second frame").value();
        assert_eq!(first_pa % u64::SZ_16K, 0);
        assert_eq!(next_pa - first_pa, u64::SZ_16K);
        assert_eq!(next, aligned + u64::SZ_4K);

        cap::cnode_revoke(&setup.path(child.value())).expect("revoke child allocations");
        assert_eq!(retype(ObjectType::Notification, notification, 1, 0), small);
        assert_eq!(retype(ObjectType::Page4K, first, 2, u64::SZ_16K), aligned);
        assert_eq!(
            cap::page_get_address(Cap::from(first)).expect("reused frame").value(),
            first_pa
        );
        qruntime::println!(
            "  Private cursors: {small:#x} -> {aligned:#x} -> {next:#x}; reused {first_pa:#x}"
        );
    }
}

unsafe fn restricted(setup: &mut Setup, kind: BootMemoryKind, selector: u64) {
    let region = setup
        .memory
        .iter()
        .find(|entry| {
            entry.kind == kind
                && match kind {
                    BootMemoryKind::Shared => {
                        entry.range.end.value() - entry.range.start.value() == selector
                    },
                    BootMemoryKind::Device => entry.range.start.value() == selector,
                    BootMemoryKind::Private => false,
                }
        })
        .expect("dedicated boot Untyped");
    let source = Cap::from(region.slot);
    let child = setup.slots(1);
    let frame = setup.slots(1);
    // SAFETY: 启动配置为示例保留该区间，派生不会写入共享页或设备寄存器。
    unsafe {
        for kind in [ObjectType::Notification, ObjectType::PageTable] {
            assert!(matches!(
                cap::untyped_retype(source, kind, 0, &setup.root, child, 1, 0),
                Err(Error::InvalidArgument { .. })
            ));
        }
        cap::untyped_retype(source, ObjectType::Untyped, u64::SZ_4K, &setup.root, child, 1, 0)
            .expect("create child Untyped");
        cap::untyped_retype(Cap::from(child), ObjectType::Page4K, 0, &setup.root, frame, 1, 0)
            .expect("create frame from child");
        let physical = cap::page_get_address(Cap::from(frame)).expect("frame physical address");
        assert_eq!(physical, region.range.start);
        qruntime::println!(
            "  {kind:?}: child and Frame at {:#x}; kernel objects rejected",
            physical.value()
        );
    }
}
