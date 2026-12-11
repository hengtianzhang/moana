//! 演示构造两级 `CNode`，移动能力并改变 guard。
//!
//! 通过复制和发送通知观察权限衰减与 badge，最后撤销派生能力。

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::cap::{
    self, CNode, Cap, CapData, CapPath, CapRights, Error, LookupError, Notification, ObjectType,
};
use moana_std::ipc::Badge;
use qsupport::{Setup, boot_info};

#[moana_std::main]
fn main() {
    // SAFETY: 根线程独占全部新 CNode 和通知对象。
    unsafe { demonstrate() };
    qruntime::print_in_cpu_order(|| {
        qruntime::println!("CPU{}: Two-level CSpace lookup", qruntime::cpuid());
        qruntime::println!("  The old guard and the wrong lookup depth both failed");
        qruntime::println!(
            "  A read-only copy could not signal; the writable copy delivered badge 0x22"
        );
        qruntime::println!(
            "  Lookup succeeded after rotating the CNode caps; revoke removed the derived caps"
        );
    });
}

unsafe fn demonstrate() {
    // SAFETY: 每个目标槽均由本根线程保留；路径明确编码 2 位 radix 和 2 位 guard。
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let top: Cap<CNode> = setup.object(ObjectType::CNode, 2);
        let leaf: Cap<CNode> = setup.object(ObjectType::CNode, 2);
        let notification: Cap<Notification> = setup.object(ObjectType::Notification, 0);
        // 两层 CNode 各用两位索引，第二层索引前还有两位 guard。
        let top_slot = |index| CapPath { root: top, index, depth: 2 };
        let leaf_slot = |parent: u64, guard: u64, index: u64| CapPath {
            root: top,
            index: (parent << 4) | (guard << 2) | index,
            depth: 6,
        };
        let temp = setup.slots(4);
        cap::cnode_mint(
            &top_slot(1),
            &setup.path(leaf.value()),
            CapRights::ALL,
            CapData::cnode(2, 2),
        )
        .expect("mint guarded leaf");
        cap::cnode_mint(
            &leaf_slot(1, 2, 0),
            &setup.path(notification.value()),
            CapRights::READ | CapRights::WRITE,
            CapData::badge(Badge::from(0x22)),
        )
        .expect("mint badged notification into leaf");
        cap::cnode_move(&leaf_slot(1, 2, 1), &leaf_slot(1, 2, 0)).expect("move within leaf");
        cap::cnode_mutate(&top_slot(2), &top_slot(1), CapData::cnode(3, 2))
            .expect("move leaf and change guard");
        // 用原 guard 和错误深度分别发起查询，再用正确路径复制能力。
        let from_leaf = leaf_slot(2, 3, 1);
        assert!(matches!(
            cap::cnode_copy(&setup.path(temp), &leaf_slot(2, 2, 1), CapRights::ALL),
            Err(Error::FailedLookup { is_source: true, reason: LookupError::GuardMismatch { .. } })
        ));
        assert!(matches!(
            cap::cnode_copy(
                &setup.path(temp),
                &CapPath { root: top, index: 0, depth: 1 },
                CapRights::ALL,
            ),
            Err(Error::FailedLookup { is_source: true, reason: LookupError::DepthMismatch { .. } })
        ));
        // 用更宽的掩码复制只读能力，观察写权限能否恢复。
        cap::cnode_copy(&setup.path(temp), &from_leaf, CapRights::READ).expect("remove Write");
        cap::cnode_copy(&setup.path(temp + 1), &setup.path(temp), CapRights::ALL)
            .expect("copy with a wider mask");
        cap::signal(Cap::from(temp + 1));
        assert_eq!(cap::try_wait(notification).value(), 0);

        cap::cnode_copy(&setup.path(temp + 2), &from_leaf, CapRights::WRITE)
            .expect("copy badged sender");
        cap::signal(Cap::from(temp + 2));
        assert_eq!(cap::wait(Cap::from(temp + 1)).value(), 0x22);
        cap::cnode_delete(&setup.path(temp + 2)).expect("delete sender copy");

        // 使用 CNode 轮换，保留两份 leaf 能力并分别设置 guard。
        cap::cnode_copy(&top_slot(3), &top_slot(2), CapRights::ALL).expect("copy leaf");
        cap::cnode_rotate(
            &top_slot(1),
            &top_slot(2),
            CapData::cnode(3, 2),
            &top_slot(3),
            CapData::cnode(1, 2),
        )
        .expect("rotate leaf capabilities");
        cap::cnode_copy(&setup.path(temp + 3), &leaf_slot(2, 1, 1), CapRights::WRITE)
            .expect("resolve rotated leaf");
        cap::signal(Cap::from(temp + 3));
        assert_eq!(cap::wait(notification).value(), 0x22);
        cap::cnode_revoke(&setup.path(notification.value())).expect("revoke badged descendants");
        assert!(matches!(
            cap::cnode_copy(&setup.path(temp + 2), &leaf_slot(1, 3, 1), CapRights::ALL),
            Err(Error::FailedLookup { is_source: true, .. })
        ));
        assert_eq!(cap::try_wait(notification).value(), 0);
    }
}
