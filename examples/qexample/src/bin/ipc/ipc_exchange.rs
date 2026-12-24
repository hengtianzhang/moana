//! Try a send and then receive in one syscall.
//!
//! The send finds no receiver. The receive phase can still accept a message or establish a reply
//! relationship for a call.

#![no_std]
#![cfg_attr(not(test), no_main)]
#![feature(macro_metavar_expr_concat)]

use core::ptr;

use moana_std::cap::{self, Cap, CapRights, Notification, ObjectType};
use moana_std::ipc::{self, Endpoint, MessageInfo, Reply};
use moana_std::moa::sizes::Sizes;
use qsupport::{Setup, Worker, boot_info, exchange_registers, park, send_registers};

const OUT: [u64; 4] = [100, 200, 300, 400];
const IN: [u64; 4] = [7, 8, 9, 10];
const BADGE: u64 = 0x55;
const LABEL: u64 = 77;

struct Exchange {
    dropped: Cap<Endpoint>,
    incoming: Cap<Endpoint>,
    reply: Cap<Reply>,
    done: Cap<Notification>,
    sent: usize,
    received: usize,
    reply_expected: bool,
}

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        // SAFETY: The root task owns all objects used here exclusively.
        unsafe { demonstrate() };
    });
}

unsafe fn demonstrate() {
    // SAFETY: Sender and incoming point to the same endpoint. Dropped
    // always has no receiving thread.
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let mut args = Exchange {
            dropped: setup.object(ObjectType::Endpoint, 0),
            incoming: setup.object(ObjectType::Endpoint, 0),
            reply: setup.object(ObjectType::Reply, 0),
            done: setup.object(ObjectType::Notification, 0),
            sent: 0,
            received: 0,
            reply_expected: false,
        };
        let incoming = setup.badge(args.incoming, CapRights::ALL, BADGE);
        let outgoing = setup.badge(args.dropped, CapRights::WRITE | CapRights::GRANT_REPLY, 0x90);
        // Sent to a destination with no receiver. The other endpoint is dedicated to
        // verifying the reception phase.
        let empty_test = args.dropped;
        args.dropped = outgoing;
        let mut worker = Worker::new(&mut setup, u64::SZ_16M, exchange);
        qruntime::println!(
            "CPU{}: Worker tries to send, then waits on a different endpoint",
            qruntime::cpuid()
        );
        for sent in 0..=4 {
            for received in 0..=4 {
                args.sent = sent;
                args.received = received;
                for reply_expected in [false, true] {
                    args.reply_expected = reply_expected;
                    let show = sent == OUT.len() && received == IN.len();
                    if show && !reply_expected {
                        qruntime::println!(
                            "  Worker tries {:?} with no receiver; send is dropped",
                            &OUT
                        );
                    }
                    worker.start(ptr::from_ref(&args) as u64);
                    worker.run_until_blocked();
                    let (badge, _) = ipc::try_recv0(empty_test.into());
                    assert_eq!(badge.value(), 0);
                    let header = MessageInfo::new(LABEL, received as u64);
                    if reply_expected {
                        if show {
                            qruntime::println!("  Root calls waiting worker with {:?}", &IN);
                        }
                        let response = exchange_registers!(
                            call,
                            _,
                            received,
                            1,
                            [incoming.erase(), header],
                            &IN
                        );
                        response.check(0, 1, &[received as u64], 1);
                        if show {
                            qruntime::println!(
                                "  Worker replied with the word count {}",
                                response.words[0]
                            );
                        }
                    } else {
                        if show {
                            qruntime::println!(
                                "  Root sends {:?} to the worker's receive endpoint",
                                &IN
                            );
                        }
                        send_registers!(send, received, [incoming.erase(), header], &IN);
                        cap::wait(args.done);
                    }
                    cap::tcb_suspend(worker.tcb).expect("stop exchange worker");
                }
            }
        }
    }
}

fn exchange(arg: u64) -> ! {
    // SAFETY: The root thread keeps the arguments alive. Only branches that require a
    // reply use the reply object.
    unsafe {
        let args = &*(arg as *const Exchange);
        let header = MessageInfo::new(0, args.sent as u64);
        let (sent, received) = (args.sent, args.received);
        let port = args.incoming.into();
        let target = args.dropped.erase();
        if args.reply_expected {
            let request = exchange_registers!(
                try_send,
                _recv_call,
                sent,
                received,
                [port, header, args.reply, target],
                &OUT
            );
            request.check(BADGE, LABEL, &IN[..received], received);
            if sent == OUT.len() && received == IN.len() {
                qruntime::println!("  Worker received call {:?}", &request.words);
            }
            ipc::reply1(args.reply, MessageInfo::new(1, 1), received as u64);
        } else {
            let message =
                exchange_registers!(try_send, _recv, sent, received, [port, header, target], &OUT);
            message.check(BADGE, LABEL, &IN[..received], received);
            if sent == OUT.len() && received == IN.len() {
                qruntime::println!("  Worker received message {:?}", &message.words);
            }
            cap::signal(args.done);
        }
    }
    park()
}
