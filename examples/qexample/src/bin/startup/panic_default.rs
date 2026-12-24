//! Trigger a worker panic with the default handler.
//!
//! The root thread receives an instruction fetch fault at the fault injection site.

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::boot::{BootMemoryKind, InitialCap};
use moana_std::cap::{
    self, Cap, CapData, CapPath, ObjectType, SchedContextFlags, SchedParams, TcbConfig,
};
use moana_std::fault::{self, Fault};
use moana_std::ipc::Badge;
use moana_std::moa::sizes::Sizes;
use qsupport::{boot_info, millis};

const DEFAULT_PANIC_ADDRESS: u64 = 0x0de0;

#[repr(align(16))]
struct WorkerStack([u8; usize::SZ_4K]);

static mut WORKER_STACK: WorkerStack = WorkerStack([0; usize::SZ_4K]);

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(demonstrate);
}

fn demonstrate() {
    // SAFETY: The startup parameters for the root task point to a valid RootBootInfo and
    // its memory trailing table.
    let memory = unsafe { boot_info().memory() };
    let ram = memory
        .iter()
        .filter(|region| region.kind == BootMemoryKind::Private)
        .max_by_key(|region| region.range.end.value() - region.range.start.value())
        .expect("worker requires private RAM");
    let cnode = CapPath { root: Cap::from(InitialCap::RootCNode.value()), index: 0, depth: 0 };
    let mut next_slot = qruntime::first_free_slot();
    let mut retype = |kind, size| {
        let slot = next_slot;
        next_slot += 1;
        // SAFETY: Root thread exclusively owns the untyped and runtime-allocated empty slot.
        unsafe { cap::untyped_retype(Cap::from(ram.slot), kind, size, &cnode, slot, 1, 0) }
            .unwrap_or_else(|error| panic!("allocate {kind:?}: {error}"));
        slot
    };
    let worker = Cap::from(retype(ObjectType::Tcb, 0));
    let endpoint = Cap::from(retype(ObjectType::Endpoint, 0));
    let reply = Cap::from(retype(ObjectType::Reply, 0));
    let sched = Cap::from(retype(ObjectType::SchedContext, 2));
    let fp = Cap::from(retype(ObjectType::FpContext, 0));
    let timeslice = millis(1);

    // SAFETY: Worker thread exclusively owns the static stack, scheduling context, and
    // floating-point context.
    // The root thread holds the capability required for configuration and uses the IPC buffer
    // already set up by the runtime to receive faults.
    let (_, fault) = unsafe {
        let stack_top = (&raw mut WORKER_STACK.0).addr() + usize::SZ_4K;
        cap::tcb_configure(worker, &TcbConfig {
            cnode: cnode.root,
            cnode_data: CapData::from(0),
            vspace: Cap::from(InitialCap::RootVSpace.value()),
            ipc_buffer: 0,
            buffer_frame: Cap::from(InitialCap::IpcBufferFrame.value()),
            sp: stack_top as u64,
            pc: panic_worker as *const () as u64,
            arg0: 0,
        })
        .expect("configure panic worker");
        // Install fault endpoints by default. Fetch faults causing panic are
        // received by the root thread.
        cap::tcb_set_fault_endpoint(worker, endpoint).expect("set worker fault endpoint");
        cap::sched_control_configure(
            Cap::from(InitialCap::SchedControl.value()),
            sched,
            &SchedParams {
                budget: timeslice,
                period: timeslice,
                extra_refills: 0,
                badge: Badge::from(0),
                flags: SchedContextFlags::empty(),
            },
        )
        .expect("configure worker budget");
        cap::sched_context_bind(sched, worker.into()).expect("bind worker budget");
        cap::fp_context_bind(fp, worker).expect("bind worker FP context");
        qruntime::println!(
            "CPU{}: Start a worker that panics without a custom handler",
            qruntime::cpuid()
        );
        cap::tcb_resume(worker).expect("start panic worker");
        fault::recv_fault(endpoint, reply).expect("receive worker fault")
    };
    let Fault::Vm { pc, address, instruction: true, .. } = &fault else {
        panic!("expected an instruction fault, received {fault:?}");
    };
    assert_eq!((*pc, *address), (DEFAULT_PANIC_ADDRESS, DEFAULT_PANIC_ADDRESS));
    // SAFETY: The root thread receives a failure from a worker thread, suspends the thread, and
    // terminates the reply relationship.
    unsafe { cap::tcb_suspend(worker) }.expect("stop faulted worker");
    qruntime::println!(
        "  Root caught an instruction fetch at unmapped {address:#x} and stopped the worker"
    );
}

fn panic_worker() -> ! {
    panic!("example worker panic");
}
