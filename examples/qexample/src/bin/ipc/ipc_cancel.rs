//! Cancel queued sends by badge.
//!
//! Queue three senders, cancel two and verify that the receiver gets the remaining message.

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::{array, ptr};

use moana_std::cap::{self, Cap, CapRights, Notification, ObjectType};
use moana_std::ipc::{self, Endpoint, MessageInfo};
use moana_std::moa::sizes::Sizes;
use qsupport::{Setup, Worker, boot_info, park};

const CANCEL: u64 = 0x11;
const KEEP: u64 = 0x22;

struct Sender {
    endpoint: Cap<Endpoint>,
    done: Cap<Notification>,
    value: u64,
}

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        // SAFETY: The root task owns all objects used here exclusively.
        unsafe { demonstrate() };
    });
}

unsafe fn demonstrate() {
    // SAFETY: The parameter remains valid until all three threads have returned from
    // the send and are suspended.
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let endpoint = setup.object(ObjectType::Endpoint, 0);
        let cancel = setup.badge(endpoint, CapRights::ALL, CANCEL);
        let keep = setup.badge(endpoint, CapRights::ALL, KEEP);
        let args: [Sender; 3] = array::from_fn(|index| Sender {
            endpoint: if index == 1 { keep } else { cancel },
            done: setup.object(ObjectType::Notification, 0),
            value: index as u64 + 1,
        });
        // First, block all three senders at the same endpoint, then cancel them by badge.
        let workers: [Worker; 3] = array::from_fn(|index| {
            let mut worker = Worker::new(&mut setup, u64::SZ_16M + index as u64 * u64::SZ_4K, send);
            worker.start(ptr::from_ref(&args[index]) as u64);
            worker.run_until_blocked();
            worker
        });
        qruntime::println!("CPU{}: Queued values 1, 2, 3 on one endpoint", qruntime::cpuid());
        qruntime::println!("  Cancel badge {CANCEL:#x} (values 1 and 3)");
        cap::cnode_cancel_badged_sends(&setup.path(cancel.value())).expect("cancel chosen badge");
        let (badge, info, value) = ipc::recv1(endpoint.into());
        assert_eq!(badge.value(), KEEP);
        assert_eq!(info, MessageInfo::new(1, 1));
        assert_eq!(value, 2);
        let (empty, _) = ipc::try_recv0(endpoint.into());
        assert_eq!(empty.value(), 0);
        qruntime::println!(
            "  Root received {value} from badge {:#x}; queue is now empty",
            badge.value()
        );
        for (arg, worker) in args.iter().zip(&workers) {
            cap::wait(arg.done);
            cap::tcb_suspend(worker.tcb).expect("stop sender");
        }
    }
}

fn send(arg: u64) -> ! {
    // SAFETY: The root thread keeps the send capability, arguments, and
    // completion notification alive.
    unsafe {
        let args = &*(arg as *const Sender);
        ipc::send1(args.endpoint.erase(), MessageInfo::new(1, 1), args.value);
        cap::signal(args.done);
    }
    park()
}
