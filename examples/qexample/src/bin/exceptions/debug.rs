//! Set breakpoints, watchpoints and single stepping on a bound `DebugContext`.
//!
//! The root thread receives debug faults on a dedicated endpoint and prints the address, fault type
//! and breakpoint ID.

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::sync::atomic::AtomicU64;

use moana_std::cap::{
    self, BreakpointAccess, BreakpointSize, BreakpointSpec, BreakpointState, BreakpointType,
    CapRights, ObjectType,
};
use moana_std::fault::{self, DebugFault};
use moana_std::moa::sizes::Sizes;
use qsupport::{Setup, boot_info};

static WATCHED: AtomicU64 = AtomicU64::new(0);

const DEBUG_BADGE: u64 = 0x41;
const STEP_COUNT: u64 = 2;

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        // SAFETY: Example of the root thread exclusively holding the debugging context and reply
        // relationship of a sample thread.
        unsafe { demonstrate() };
    });
}

unsafe fn demonstrate() {
    let (code, watch, step) = probes();
    let address = &raw const WATCHED as u64;
    // SAFETY: Instruction entry and observation addresses are provided by this image. Worker
    // threads run only under the supervision of the root thread.
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let object = setup.object(ObjectType::DebugContext, 0);
        let thread = setup.object(ObjectType::Tcb, 0);
        let endpoint = setup.object(ObjectType::Endpoint, 0);
        let delivery = setup.badge(endpoint, CapRights::ALL, DEBUG_BADGE);
        let reply = setup.object(ObjectType::Reply, 0);
        let mut config = setup.thread_config(u64::SZ_16M, 1, code, address);
        setup.bind_timeslice(thread);
        setup.bind_fp(thread);
        cap::tcb_set_debug_endpoint(thread, delivery).expect("set dedicated debug endpoint");
        cap::debug_bind(object, thread).expect("bind debug context");

        qruntime::println!(
            "CPU{}: Observe a worker through a debug endpoint (badge {DEBUG_BADGE:#x})",
            qruntime::cpuid()
        );
        let specs = [
            (
                "Stop before executing an instruction",
                code,
                BreakpointSpec::Instruction { addr: code },
                BreakpointState::Instruction { addr: code },
                BreakpointType::Instruction,
                code,
            ),
            (
                "Stop when the worker writes the watched address",
                watch,
                BreakpointSpec::Data {
                    addr: address,
                    size: BreakpointSize::BYTES_8,
                    access: BreakpointAccess::Write,
                },
                BreakpointState::Data {
                    addr: address,
                    size: BreakpointSize::BYTES_8,
                    access: BreakpointAccess::Write,
                },
                BreakpointType::Data,
                address,
            ),
            (
                "Run two instructions in single-step mode",
                step,
                BreakpointSpec::SingleStep { count: STEP_COUNT },
                BreakpointState::SingleStep { remaining: STEP_COUNT },
                BreakpointType::SingleStep,
                step + 4 * STEP_COUNT,
            ),
        ];
        // Enable only one debug condition per round and clear it after a fault is detected.
        for (action, entry, spec, state, kind, hit) in &specs {
            qruntime::println!("  {action}");
            config.pc = *entry;
            cap::tcb_configure(thread, &config).expect("configure probe");
            let id = cap::debug_set_breakpoint(object, spec).expect("install breakpoint");
            assert_eq!(&cap::debug_get_breakpoint(object, id).expect("query breakpoint"), state);
            cap::tcb_resume(thread).expect("run probe");
            let (badge, observed) =
                fault::recv_fault_debug(endpoint, reply).expect("receive debug event");
            assert_eq!(badge.value(), DEBUG_BADGE);
            verify(&observed, *kind, *hit, id.value());
            cap::tcb_suspend(thread).expect("stop probe");
            cap::debug_unset_breakpoint(object, id).expect("remove breakpoint");
            assert!(cap::debug_get_breakpoint(object, id).is_err());
        }
        cap::debug_unbind(object).expect("unbind debug context");
        qruntime::println!("  Cleared each breakpoint and unbound the debug context");
    }
}

fn verify(event: &DebugFault, kind: BreakpointType, address: u64, id: u64) {
    assert_eq!((event.kind, event.address, event.id.value()), (kind, address, id));
    qruntime::println!(
        "    Root received {:?}: id={}, address={:#x}, PC={:#x}",
        event.kind,
        event.id.value(),
        event.address,
        event.pc
    );
}

#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = ""))]
core::arch::global_asm!(
    ".pushsection .text.debug_probes, \"ax\"",
    ".p2align 2",
    "debug_instruction: nop",
    "1: b 1b",
    "debug_watch: str xzr, [x0]",
    "1: b 1b",
    "debug_step: nop",
    "nop",
    "nop",
    "1: b 1b",
    ".popsection",
);

fn probes() -> (u64, u64, u64) {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            unsafe extern "C" {
                fn debug_instruction();
                fn debug_watch();
                fn debug_step();
            }
            (
                debug_instruction as *const () as u64,
                debug_watch as *const () as u64,
                debug_step as *const () as u64,
            )
        },
        _ => {
            unreachable!()
        },
    }
}
