//! Move capabilities and change guards in a two-level `CNode` hierarchy.
//!
//! Derive a notification capability with reduced rights, check the delivered badge and revoke the
//! derived capability.

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::cap::{
    self, CNode, Cap, CapData, CapPath, CapRights, Error, LookupError, Notification, ObjectType,
};
use moana_std::ipc::Badge;
use qsupport::{Setup, boot_info};

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        // SAFETY: The root task owns all objects used here exclusively.
        unsafe { demonstrate() };
    });
}

unsafe fn demonstrate() {
    // SAFETY: Each target slot is retained by the root thread. The path explicitly encodes 2-bit
    // radix and 2-bit guard.
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let top: Cap<CNode> = setup.object(ObjectType::CNode, 2);
        let leaf: Cap<CNode> = setup.object(ObjectType::CNode, 2);
        let notification: Cap<Notification> = setup.object(ObjectType::Notification, 0);
        // Each CNode uses two index bits at the second level, with two additional guard bits
        // preceding the second-level index.
        let top_slot = |index| CapPath { root: top, index, depth: 2 };
        let leaf_slot = |parent: u64, guard: u64, index: u64| CapPath {
            root: top,
            index: (parent << 4) | (guard << 2) | index,
            depth: 6,
        };
        let temp = setup.slots(4);
        qruntime::println!(
            "CPU{}  Find a Notification in a two-level capability table",
            qruntime::cpuid()
        );
        qruntime::println!("  Path fields: top slot / guard / leaf slot");
        qruntime::println!("  Install Notification at 1/2/0; move it to 1/2/1");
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
        qruntime::println!("  Move leaf table to top slot 2 and set guard to 3");
        cap::cnode_mutate(&top_slot(2), &top_slot(1), CapData::cnode(3, 2))
            .expect("move leaf and change guard");
        // Issue queries using the original guard and error depth, then copy the capability along
        // the correct path.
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
        qruntime::println!("  Lookup 2/2/1: wrong guard. A one-bit path: too short");
        // Copy read-only capability with a wider mask and observe if write
        // permission can be restored.
        cap::cnode_copy(&setup.path(temp), &from_leaf, CapRights::READ).expect("remove Write");
        qruntime::println!("  Lookup 2/3/1: found. Try signaling with a read-only copy");
        cap::cnode_copy(&setup.path(temp + 1), &setup.path(temp), CapRights::ALL)
            .expect("copy with a wider mask");
        cap::signal(Cap::from(temp + 1));
        assert_eq!(cap::try_wait(notification).value(), 0);

        qruntime::println!("  No notification. Try again with a writable copy");
        cap::cnode_copy(&setup.path(temp + 2), &from_leaf, CapRights::WRITE)
            .expect("copy badged sender");
        cap::signal(Cap::from(temp + 2));
        let badge = cap::wait(Cap::from(temp + 1)).value();
        assert_eq!(badge, 0x22);
        qruntime::println!("  Receiver got badge {badge:#x}");
        cap::cnode_delete(&setup.path(temp + 2)).expect("delete sender copy");

        // Use CNode rotation to retain two copies of the leaf capability and set guards for each.
        cap::cnode_copy(&top_slot(3), &top_slot(2), CapRights::ALL).expect("copy leaf");
        qruntime::println!("  Rotate leaf capabilities, then look up 2/1/1");
        cap::cnode_rotate(
            &top_slot(1),
            &top_slot(2),
            CapData::cnode(3, 2),
            &top_slot(3),
            CapData::cnode(1, 2),
        )
        .expect("rotate leaf capabilities");
        let rotated = leaf_slot(2, 1, 1);
        cap::cnode_copy(&setup.path(temp + 3), &rotated, CapRights::WRITE)
            .expect("resolve rotated leaf");
        cap::signal(Cap::from(temp + 3));
        assert_eq!(cap::wait(notification).value(), 0x22);
        qruntime::println!("  Found the same Notification. Revoke its derived capabilities");
        cap::cnode_revoke(&setup.path(notification.value())).expect("revoke badged descendants");
        for path in &[rotated, leaf_slot(1, 3, 1)] {
            assert_eq!(
                cap::cnode_copy(&setup.path(temp + 2), path, CapRights::ALL),
                Err(Error::FailedLookup {
                    is_source: true,
                    reason: LookupError::MissingCapability { bits_left: 0 },
                }),
            );
        }
        assert_eq!(cap::try_wait(notification).value(), 0);
        qruntime::println!("  Look up 2/1/1 again: the leaf slot is empty");
    }
}
