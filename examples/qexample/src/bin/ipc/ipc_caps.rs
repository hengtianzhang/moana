//! Transfer capabilities through the IPC buffer.
//!
//! A capability for the receiving endpoint unwraps to a badge. A notification capability goes into
//! the designated empty slot.

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::ptr;

use moana_std::cap::{self, Cap, CapRights, Notification, ObjectType};
use moana_std::ipc::{self, Endpoint, IpcBuffer, MessageInfo};
use moana_std::moa::sizes::Sizes;
use qsupport::{Setup, boot_info, park};

const BUFFER: usize = usize::SZ_32M;
const SENDER_BADGE: u64 = 0x10;
const UNWRAPPED_BADGE: u64 = 0x20;
const NOTIFICATION_BADGE: u64 = 0x40;

struct Transfer {
    send: Cap<Endpoint>,
    unwrapped: Cap<Endpoint>,
    notification: Cap<Notification>,
}

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        // SAFETY: The root task owns all objects used here exclusively.
        unsafe { demonstrate() };
    });
}

unsafe fn demonstrate() {
    // SAFETY: Each thread uses an independent buffer. The capability to the receive slot is
    // retained by the root task.
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let port = setup.object(ObjectType::Endpoint, 0);
        let notification = setup.object(ObjectType::Notification, 0);
        let args = Transfer {
            send: setup.badge(port, CapRights::ALL, SENDER_BADGE),
            unwrapped: setup.badge(port, CapRights::WRITE, UNWRAPPED_BADGE),
            notification: setup.badge(notification, CapRights::WRITE, NOTIFICATION_BADGE),
        };
        let dest = setup.slots(1);
        let path = setup.path(dest);
        let buffer = ipc::ipc_buffer();
        // Reserve a root CNode slot for receiving actual capability.
        IpcBuffer::from_ptr(buffer).set_receive_path(path.root, path.index, path.depth);
        assert_eq!(IpcBuffer::from_ptr(buffer).receive_path(), (path.root, path.index, path.depth));

        let tcb = setup.object(ObjectType::Tcb, 0);
        let mut config = setup.thread_config(
            u64::SZ_16M,
            1,
            send_caps as *const () as u64,
            ptr::from_ref(&args) as u64,
        );
        config.buffer_frame = setup.page(BUFFER as u64);
        config.ipc_buffer = BUFFER as u64;
        IpcBuffer::init(ptr::with_exposed_provenance_mut(BUFFER));
        cap::tcb_configure(tcb, &config).expect("configure capability sender");
        setup.bind_timeslice(tcb);
        setup.bind_fp(tcb);
        qruntime::println!(
            "CPU{}: Worker sends an Endpoint cap and a Notification cap",
            qruntime::cpuid()
        );
        cap::tcb_resume(tcb).expect("start sender");

        let (badge, info) = ipc::recv0(port.into());
        assert_eq!(badge.value(), SENDER_BADGE);
        assert_eq!(info, MessageInfo::received(2, 1, 2, 0));
        // A capability for a single endpoint occupies a dequeue slot. Only the actual derived
        // Notification consumes a receive slot.
        let unwrapped = IpcBuffer::from_ptr(buffer).badge(0).value();
        assert_eq!(unwrapped, UNWRAPPED_BADGE);
        qruntime::println!(
            "  Root received Endpoint badge {unwrapped:#x} and a Notification cap in slot {dest}"
        );
        cap::signal(Cap::from(dest));
        let delivered = cap::wait(notification).value();
        assert_eq!(delivered, NOTIFICATION_BADGE);
        cap::tcb_suspend(tcb).expect("stop sender");
        qruntime::println!(
            "  Root signaled through slot {dest}; Notification delivered badge {delivered:#x}"
        );
    }
}

fn send_caps(arg: u64) -> ! {
    // SAFETY: Parameters, endpoints, and the IPC buffer bound to this thread are
    // kept alive by the root task.
    unsafe {
        let args = &*(arg as *const Transfer);
        let buffer = IpcBuffer::from_ptr(ptr::with_exposed_provenance_mut(BUFFER));
        buffer.set_cap(0, args.unwrapped);
        buffer.set_cap(1, args.notification);
        ipc::send0(args.send.erase(), MessageInfo::with_caps(2, 2, 0));
    }
    park()
}
