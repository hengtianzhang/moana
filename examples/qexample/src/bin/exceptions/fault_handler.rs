//! Supervise a worker through a fault endpoint.
//!
//! Trigger a capability lookup fault, an unknown syscall, a user exception and a virtual memory
//! fault. Use the badge to distinguish faults from ordinary IPC.

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::cap::{self, Cap, CapRights, ObjectType};
use moana_std::fault::{self, Fault};
use moana_std::ipc::{self, IpcBuffer, MessageInfo};
use moana_std::moa::sizes::Sizes;
use qsupport::{Setup, Worker, boot_info, park};

const MISSING_CAP: u64 = u64::MAX;
const UNKNOWN_SYSCALL: u64 = 0x1234;
const UNMAPPED: u64 = 0x800;
const DEDICATED: u64 = 0x10;
const BUSINESS: u64 = 0x20;
const SHARED_FAULT: u64 = 0x40;

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        // SAFETY: The root thread exclusively owns worker threads, fault endpoints, reply objects,
        // and receive buffers.
        unsafe { demonstrate() };
    });
}

unsafe fn demonstrate() {
    // SAFETY: Only send faults and business requests to this root thread's endpoint
    // responsible for reception.
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let port = setup.object(ObjectType::Endpoint, 0);
        let reply = setup.object(ObjectType::Reply, 0);
        let dedicated = setup.badge(port, CapRights::ALL, DEDICATED);
        let mut worker = Worker::new(&mut setup, u64::SZ_16M, trigger);
        cap::tcb_set_fault_endpoint(worker.tcb, dedicated).expect("set dedicated fault endpoint");
        qruntime::println!("CPU{}: Faults received from the supervised worker", qruntime::cpuid());
        for (mode, action) in [
            "receive using an invalid capability",
            "call an unknown syscall",
            "execute an undefined instruction",
            "read an unmapped address",
        ]
        .iter()
        .enumerate()
        {
            qruntime::println!("  Worker tries to {action}");
            worker.start(mode as u64);
            let (badge, observed) = fault::recv_fault(port, reply).expect("receive fault");
            assert_eq!(badge.value(), DEDICATED);
            match (&observed, mode) {
                (Fault::Capability { address, receive: true, reason, .. }, 0) => {
                    assert_eq!(*address, MISSING_CAP);
                    qruntime::println!("  Capability lookup at {address:#x}: {reason:?}");
                },
                (Fault::UnknownSyscall { number, pc, args, .. }, 1) => {
                    assert_eq!(*number, UNKNOWN_SYSCALL);
                    assert_eq!(args[0], 42);
                    qruntime::println!("  Unknown syscall {number:#x} at {pc:#x}, x0={}", args[0]);
                },
                (Fault::UserException { pc, esr, .. }, 2) => {
                    qruntime::println!("  User exception at {pc:#x}, ESR={esr:#x}");
                },
                (Fault::Vm { address, instruction: false, .. }, 3) => {
                    assert_eq!(*address, UNMAPPED);
                    qruntime::println!("  Data access fault at {address:#x}");
                },
                _ => panic!("unexpected fault: {observed:?}"),
            }
            cap::tcb_suspend(worker.tcb).expect("stop faulted worker");
        }

        // Business and fault sharing a single endpoint, distinguished by their respective badge to
        // identify message origin.
        let business = setup.badge(port, CapRights::WRITE | CapRights::GRANT_REPLY, BUSINESS);
        let faults = setup.badge(port, CapRights::ALL, SHARED_FAULT);
        let mut worker = Worker::new(&mut setup, u64::SZ_16M + u64::SZ_4K, send_then_fault);
        cap::tcb_set_fault_endpoint(worker.tcb, faults).expect("route faults to shared endpoint");
        qruntime::println!("  Send a normal message, then fault on the same endpoint");
        worker.start(business.value());
        let (badge, header, data, ..) = ipc::recv_call4(port.into(), reply);
        assert_eq!((badge.value(), header, data), (BUSINESS, MessageInfo::new(7, 1), 123));
        let (badge, header, a, b, c, d) = ipc::recv_call4(port.into(), reply);
        assert_eq!(badge.value(), SHARED_FAULT);
        let observed = {
            let buffer = IpcBuffer::from_ptr(ipc::ipc_buffer());
            fault::decode_fault(header, a, b, c, d, &buffer.msg[4..])
                .expect("decode fault on shared endpoint")
        };
        assert!(matches!(observed, Fault::Vm { address: UNMAPPED, instruction: false, .. }));
        cap::tcb_suspend(worker.tcb).expect("stop shared-endpoint worker");
        qruntime::println!(
            "  Shared endpoint: message {data} at badge {BUSINESS:#x}, VM fault at {SHARED_FAULT:#x}"
        );
    }
}

fn trigger(mode: u64) -> ! {
    if mode == 0 {
        // SAFETY: The thread specifically probes invalid capability addresses and has been
        // configured with fault endpoints.
        unsafe { ipc::recv0(Cap::from(MISSING_CAP)) };
        park();
    }
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            match mode {
                1 => {
                    // SAFETY: The worker thread passes the unknown-call register context to its
                    // supervisory endpoint.
                    unsafe {
                        core::arch::asm!("svc #0", in("x0") 42u64, in("x8") UNKNOWN_SYSCALL,
                            options(noreturn));
                    }
                },
                2 => {
                    // SAFETY: UDF triggered by undefined instruction exception
                    // received by the root thread.
                    unsafe { core::arch::asm!("udf #0", options(noreturn)) }
                },
                _ => {
                    // SAFETY: Page zero is unmapped. The kernel delivers this data abort to the
                    // supervisor endpoint.
                    unsafe {
                        core::arch::asm!("ldr xzr, [{address}]", "1: b 1b", address = in(reg) UNMAPPED,
                            options(noreturn));
                    }
                },
            }
        },
        _ => {
            unreachable!()
        },
    }
}

fn send_then_fault(endpoint: u64) -> ! {
    // SAFETY: The parameter is the business send capability delivered to the root thread, with all
    // messages located in registers.
    unsafe { ipc::send1(Cap::from(endpoint), MessageInfo::new(7, 1), 123) };
    trigger(3)
}
