//! Send and receive zero to four words in registers.
//!
//! Compare a nonblocking receive on an empty endpoint with the two blocking cases where the
//! receiver waits first or the sender queues first.

#![no_std]
#![cfg_attr(not(test), no_main)]
#![feature(macro_metavar_expr_concat)]

use core::ptr;

use moana_std::boot::InitialCap;
use moana_std::cap::{self, Cap, CapRights, Notification, ObjectType, Priority};
use moana_std::ipc::{Endpoint, MessageInfo};
use moana_std::moa::sizes::Sizes;
use qsupport::{
    Setup, Worker, boot_info, counter, millis, park, receive_registers, send_registers, tick_rate,
};

const WORDS: [u64; 4] = [10, 20, 30, 40];
const BADGE: u64 = 7;
const LABEL: u64 = 11;

struct Transfer {
    sender: Cap<Endpoint>,
    done: Cap<Notification>,
    sent: usize,
    blocking: bool,
}

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        // SAFETY: The root task owns all objects used here exclusively.
        unsafe { demonstrate() };
    });
}

unsafe fn demonstrate() {
    // SAFETY: Only one worker thread uses the endpoint per round, and parameters are updated only
    // after the thread is suspended.
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let port = setup.object(ObjectType::Endpoint, 0);
        let mut transfer = Transfer {
            sender: setup.badge(port, CapRights::WRITE | CapRights::GRANT_REPLY, BADGE),
            done: setup.object(ObjectType::Notification, 0),
            sent: 0,
            blocking: false,
        };
        let mut worker = Worker::new(&mut setup, u64::SZ_16M, send);
        let authority = Cap::from(InitialCap::RootTcb.value());
        let timeout = tick_rate().nanos_to_ticks_ceil(millis(1000)).unwrap();
        qruntime::println!("CPU{}: Compare nonblocking send with a queued send", qruntime::cpuid());
        for sent in 0..=4 {
            for kept in 0..=4 {
                transfer.sent = sent;
                transfer.blocking = false;
                let header = MessageInfo::new(LABEL, sent as u64);
                // Keep the endpoint empty initially, verify non-blocking send does not queue.
                send_registers!(try_send, sent, [transfer.sender.erase(), header], &WORDS);
                let empty = receive_registers!(try_recv, kept, [port.into()]);
                assert_eq!(empty.badge.value(), 0);
                let show = sent == WORDS.len() && kept == WORDS.len();
                if show {
                    qruntime::println!(
                        "  TrySend {:?} with no receiver: endpoint stayed empty",
                        &WORDS
                    );
                    qruntime::println!("  Root waits first; worker tries the same send");
                }

                // The root thread has higher priority and enters blocked reception first, then
                // allows senders to run.
                cap::tcb_set_priority(worker.tcb, authority, Priority::MIN)
                    .expect("lower sender priority");
                worker.start(ptr::from_ref(&transfer) as u64);
                let message = receive_registers!(recv, kept, [port.into()]);
                message.check(BADGE, LABEL, &WORDS[..sent], kept);
                cap::wait(transfer.done);
                cap::tcb_suspend(worker.tcb).expect("stop nonblocking sender");

                if show {
                    qruntime::println!("  Root received {:?}", &message.words);
                    qruntime::println!("  Worker sends first and waits; root tries to receive");
                }
                // Reverse the order so that the blocking sender is queued
                // first, then attempt to receive.
                transfer.blocking = true;
                worker.start(ptr::from_ref(&transfer) as u64);
                let deadline = counter() + timeout;
                loop {
                    worker.run_until_blocked();
                    let message = receive_registers!(try_recv, kept, [port.into()]);
                    if message.badge.value() != 0 {
                        message.check(BADGE, LABEL, &WORDS[..sent], kept);
                        if show {
                            qruntime::println!("  Root received queued words {:?}", &message.words);
                        }
                        break;
                    }
                    assert!(counter() < deadline, "blocking sender did not enqueue");
                }
                cap::wait(transfer.done);
                cap::tcb_suspend(worker.tcb).expect("stop blocking sender");
            }
        }
    }
}

fn send(arg: u64) -> ! {
    // SAFETY: The root thread keeps the arguments alive. The message fits in registers.
    unsafe {
        let args = &*(arg as *const Transfer);
        let header = MessageInfo::new(LABEL, args.sent as u64);
        if args.blocking {
            send_registers!(send, args.sent, [args.sender.erase(), header], &WORDS);
        } else {
            send_registers!(try_send, args.sent, [args.sender.erase(), header], &WORDS);
        }
        cap::signal(args.done);
    }
    park()
}
