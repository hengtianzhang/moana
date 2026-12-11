//! 演示未注册自定义回调时的默认 panic 行为。
//!
//! 工作线程触发 panic，根线程从故障端点收到取指故障。

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::{ptr, slice};

use moana_std::boot::{BootMemory, BootMemoryKind, InitialCap, RootBootInfo, bootarg};
use moana_std::cap::{
    self, Cap, CapData, CapPath, ObjectType, SchedContextFlags, SchedParams, TcbConfig,
};
use moana_std::fault::{self, Fault};
use moana_std::ipc::Badge;
use moana_std::moa::sizes::Sizes;
use moana_std::moa::time::{NSEC_PER_MSEC, TimeNs};

const DEFAULT_PANIC_ADDRESS: u64 = 0x0de0;

#[repr(align(16))]
struct WorkerStack([u8; usize::SZ_4K]);

static mut WORKER_STACK: WorkerStack = WorkerStack([0; usize::SZ_4K]);

#[moana_std::main]
fn main() {
    // SAFETY: 根任务的启动参数指向有效的 RootBootInfo 及其内存尾表。
    let memory = unsafe {
        let address = bootarg();
        let info = &*ptr::with_exposed_provenance::<RootBootInfo>(address);
        let table = ptr::with_exposed_provenance(address + info.memory.offset as usize);
        slice::from_raw_parts::<BootMemory>(table, info.memory.count as usize)
    };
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
        // SAFETY: 根线程独占源 Untyped 和运行时分配之后的空槽。
        unsafe { cap::untyped_retype(Cap::from(ram.slot), kind, size, &cnode, slot, 1, 0) }
            .unwrap_or_else(|error| panic!("allocate {kind:?}: {error}"));
        slot
    };
    let worker = Cap::from(retype(ObjectType::Tcb, 0));
    let endpoint = Cap::from(retype(ObjectType::Endpoint, 0));
    let reply = Cap::from(retype(ObjectType::Reply, 0));
    let sched = Cap::from(retype(ObjectType::SchedContext, 2));
    let fp = Cap::from(retype(ObjectType::FpContext, 0));
    let timeslice = TimeNs::from(NSEC_PER_MSEC);

    // SAFETY: 工作线程独占静态栈、调度上下文和浮点上下文。
    // 根线程持有配置所需的能力，并使用运行时已经设置的 IPC buffer 接收故障。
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
        // 先安装故障端点，默认 panic 的取指故障由根线程接收。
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
        cap::tcb_resume(worker).expect("start panic worker");
        fault::recv_fault(endpoint, reply).expect("receive worker fault")
    };
    let Fault::Vm { pc, address, instruction: true, .. } = &fault else {
        panic!("expected an instruction fault, received {fault:?}");
    };
    assert_eq!((*pc, *address), (DEFAULT_PANIC_ADDRESS, DEFAULT_PANIC_ADDRESS));
    // SAFETY: 根线程收到工作线程的故障，挂起该线程并结束回复关系。
    unsafe { cap::tcb_suspend(worker) }.expect("stop faulted worker");
    qruntime::print_in_cpu_order(|| {
        qruntime::println!(
            "CPU{}: default panic: instruction fault at {address:#x} (PC {pc:#x})",
            qruntime::cpuid()
        );
    });
}

fn panic_worker() -> ! {
    panic!("example worker panic");
}
