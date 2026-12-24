//! Measure per-thread and core-wide events with `PmuControl`.
//!
//! Each iteration reads scattered locations in a 2 MiB region. Report raw counts, instructions per
//! cycle and events per thousand retired instructions. Mark unavailable events as
//! `<not supported>`. Size each PMU context for the events in its batch.

#![no_std]
#![cfg_attr(not(test), no_main)]

use core::hint::black_box;
use core::mem::size_of;

use moana_std::boot::{InitialCap, RootBootInfo};
use moana_std::cap::{
    self, Cap, CapRights, Error, ObjectType, PmuContext, PmuControl, PmuCount, PmuEvent, PmuScope,
};
use moana_std::ipc::{self, Endpoint, MessageInfo, Reply};
use moana_std::moa::sizes::Sizes;
use qsupport::{Setup, Worker, boot_info};

const WORK: u64 = 8_192;

const DATA_BYTES: usize = usize::SZ_2M;
const LINE_BYTES: usize = usize::SZ_64;
const LINES: usize = DATA_BYTES / LINE_BYTES;

const CYCLES: PmuEvent = PmuEvent::CPU_CYCLES;
const INSTRUCTIONS: PmuEvent = PmuEvent::INST_RETIRED;
const EMPTY: PmuCount = PmuCount { event: CYCLES, count: 0 };

const EVENTS: [PmuEvent; 7] = [
    CYCLES,
    INSTRUCTIONS,
    PmuEvent::BR_MIS_PRED,
    PmuEvent::L1I_CACHE_REFILL,
    PmuEvent::L1D_CACHE_REFILL,
    PmuEvent::LL_CACHE_MISS,
    PmuEvent::DTLB_WALK,
];

// The loader allocates a separate BSS for the per-core root task. The example
// only reads from this data.
static mut DATA: [u64; DATA_BYTES / size_of::<u64>()] = [0; DATA_BYTES / size_of::<u64>()];

struct WorkerArgs {
    endpoint: Cap<Endpoint>,
    reply: Cap<Reply>,
}

#[moana_std::main]
fn main() {
    qruntime::print_in_cpu_order(|| {
        // SAFETY: The root thread exclusively owns the IPC buffer and the
        // capability slot for this example.
        unsafe { demonstrate() };
    });
}

unsafe fn demonstrate() {
    // SAFETY: Root thread keeps alive this example object and the thread entry parameters.
    unsafe {
        let cpu = qruntime::cpuid();
        let boot = boot_info();
        let mut setup = Setup::new(boot, qruntime::first_free_slot());
        let control = Cap::from(InitialCap::PmuControl.value());
        if !boot.has_pmu_event(CYCLES) {
            assert_eq!(boot.pmu_events, [0; 2]);
            let slot = setup.slots(1);
            assert_eq!(
                cap::untyped_retype(
                    setup.private,
                    ObjectType::PmuContext,
                    1,
                    &setup.root,
                    slot,
                    1,
                    0
                ),
                Err(Error::IllegalOperation),
            );
            assert_eq!(
                cap::pmu_configure(control, Cap::from(slot), &PmuScope::Core, &[CYCLES]),
                Err(Error::IllegalOperation),
            );
            qruntime::println!("CPU{cpu}: PMUv3 is unavailable");
            return;
        }

        let mut events = [CYCLES; EVENTS.len()];
        let mut count = 0;
        for event in EVENTS {
            if boot.has_pmu_event(event) {
                events[count] = event;
                count += 1;
            }
        }
        qruntime::println!("CPU{cpu}");

        let slot = setup.slots(2);
        let capacity = allocate_contexts(&setup, slot, count);
        let pmu = Cap::from(slot);
        let core = Cap::from(slot + 1);
        check_authority(&mut setup, control, pmu);
        measure_thread(&mut setup, control, pmu, core, &events[..count], capacity);
        report_unavailable(boot);
    }
}

unsafe fn allocate_contexts(setup: &Setup, slot: u64, requested: usize) -> usize {
    let capacity = requested as u64;
    // SAFETY: Caller holds exclusive access to the untyped, IPC buffer, and two target empty slots.
    unsafe {
        match cap::untyped_retype(
            setup.private,
            ObjectType::PmuContext,
            capacity,
            &setup.root,
            slot,
            2,
            0,
        ) {
            Ok(_) => requested,
            Err(Error::OutOfRange { max, .. }) => {
                let count = usize::try_from(max).expect("counter limit fits in usize");
                assert!((2..requested).contains(&count));
                cap::untyped_retype(
                    setup.private,
                    ObjectType::PmuContext,
                    max,
                    &setup.root,
                    slot,
                    2,
                    0,
                )
                .expect("allocate smaller PMU contexts");
                count
            },
            Err(error) => panic!("allocate PMU contexts: {error:?}"),
        }
    }
}

unsafe fn check_authority(setup: &mut Setup, control: Cap<PmuControl>, pmu: Cap<PmuContext>) {
    // SAFETY: Root thread exclusively holds the capability slot and IPC buffer. Target context is
    // not yet configured.
    unsafe {
        let mut result = [EMPTY; 1];
        assert_eq!(cap::pmu_start(pmu), Err(Error::IllegalOperation));
        assert_eq!(cap::pmu_read(pmu, &mut result), Err(Error::IllegalOperation));
        let slot = setup.slots(1);
        cap::cnode_copy(&setup.path(slot), &setup.path(control.value()), CapRights::NONE)
            .expect("derive control without configure rights");
        let restricted = Cap::from(slot);
        assert_eq!(
            cap::pmu_configure(restricted, pmu, &PmuScope::Core, &[CYCLES]),
            Err(Error::IllegalOperation),
        );
        cap::cnode_delete(&setup.path(slot)).expect("delete restricted control copy");
        assert_eq!(cap::pmu_start(pmu), Err(Error::IllegalOperation));
    }
}

unsafe fn measure_thread(
    setup: &mut Setup,
    control: Cap<PmuControl>,
    pmu: Cap<PmuContext>,
    core: Cap<PmuContext>,
    supported: &[PmuEvent],
    capacity: usize,
) {
    // SAFETY: The worker thread runs within this function and suspends, with the entry parameter
    // valid during this period.
    unsafe {
        let args = WorkerArgs {
            endpoint: setup.object(ObjectType::Endpoint, 0),
            reply: setup.object(ObjectType::Reply, 0),
        };
        let mut worker = Worker::new(setup, u64::SZ_16M, serve);
        let scope = PmuScope::Thread(worker.tcb);
        let (events, remaining) = supported.split_at(capacity);
        cap::pmu_configure(control, core, &PmuScope::Core, events)
            .expect("authorize core measurement");
        cap::pmu_configure(control, pmu, &scope, events).expect("authorize worker measurement");
        assert!(matches!(
            cap::pmu_configure(control, pmu, &PmuScope::Core, &[CYCLES, CYCLES]),
            Err(Error::InvalidArgument { index: 2 } | Error::OutOfRange { min: 1, max: 1 }),
        ));
        worker.start(&raw const args as u64);
        worker.run_until_blocked();

        cap::pmu_start(pmu).expect("start worker counters");
        assert_eq!(cap::pmu_start(core), Err(Error::ResourceBusy));
        assert_eq!(cap::pmu_configure(control, pmu, &scope, events), Err(Error::ResourceBusy),);
        let mut first = [EMPTY; EVENTS.len()];
        let mut current = [EMPTY; EVENTS.len()];
        assert_eq!(cap::pmu_read(pmu, &mut first), Ok(events.len()));
        assert_eq!(first[0], EMPTY);
        let message = MessageInfo::new(0, 1);
        ipc::call1_0(args.endpoint.erase(), message, WORK);
        assert_eq!(cap::pmu_read(pmu, &mut first), Ok(events.len()));
        for (result, &event) in first.iter().zip(events) {
            assert_eq!(result.event, event);
        }
        assert!(first[0].count > 0);
        work(4 * WORK);
        assert_eq!(cap::pmu_read(pmu, &mut current), Ok(events.len()));
        assert_eq!(first, current);
        ipc::call1_0(args.endpoint.erase(), message, WORK);
        assert_eq!(cap::pmu_read(pmu, &mut current), Ok(events.len()));
        assert!(current[0].count > first[0].count);

        cap::pmu_stop(pmu).expect("stop worker counters");
        let oversized = [CYCLES; EVENTS.len() + 1];
        assert_eq!(
            cap::pmu_configure(control, pmu, &PmuScope::Core, &oversized[..=capacity]),
            Err(Error::OutOfRange { min: 1, max: capacity as u64 }),
        );
        ipc::call1_0(args.endpoint.erase(), message, WORK);
        assert_eq!(cap::pmu_read(pmu, &mut first), Ok(events.len()));
        assert_eq!(first, current);
        report("worker thread (EL0)", &current[..events.len()]);

        let read_slot = setup.slots(1);
        cap::cnode_copy(&setup.path(read_slot), &setup.path(core.value()), CapRights::READ)
            .expect("derive read-only context");
        let read_core = Cap::from(read_slot);
        assert_eq!(cap::pmu_start(read_core), Err(Error::IllegalOperation));
        assert_eq!(
            cap::pmu_configure(control, read_core, &PmuScope::Core, events),
            Err(Error::InvalidCapability { index: 0 }),
        );
        measure_core(core, pmu, args.endpoint, events.len());
        assert_eq!(cap::pmu_read(read_core, &mut first), Ok(events.len()));
        assert!(first[0].count > 0);
        report("CPU (EL0 + EL1)", &first[..events.len()]);
        cap::cnode_delete(&setup.path(read_slot)).expect("delete read-only context copy");

        if !remaining.is_empty() {
            report_remaining(control, pmu, core, &scope, args.endpoint, supported, events.len());
            cap::pmu_configure(control, pmu, &scope, events).expect("restore worker event group");
        }
        cap::pmu_start(pmu).expect("restart worker counters");
        ipc::call1_0(args.endpoint.erase(), message, WORK);
        assert_eq!(cap::pmu_read(pmu, &mut current), Ok(events.len()));
        cap::tcb_suspend(worker.tcb).expect("suspend worker");
        cap::cnode_delete(&setup.path(worker.tcb.value())).expect("destroy measured TCB");
        assert_eq!(cap::pmu_start(pmu), Err(Error::IllegalOperation));
        assert_eq!(cap::pmu_read(pmu, &mut first), Ok(events.len()));
        assert_eq!(first, current);
        cap::pmu_start(core).expect("thread deletion released PMU");
        cap::cnode_delete(&setup.path(core.value())).expect("release active core context");
        cap::pmu_configure(control, pmu, &PmuScope::Core, &[CYCLES])
            .expect("configure one event in the stopped context");
        assert_eq!(cap::pmu_read(pmu, &mut first), Ok(1));
        assert_eq!(first[0], EMPTY);
        cap::pmu_configure(control, pmu, &PmuScope::Core, events).expect("authorize core scope");
        assert_eq!(cap::pmu_read(pmu, &mut first), Ok(events.len()));
        cap::pmu_start(pmu).expect("start after deleting previous core context");
        cap::pmu_stop(pmu).expect("stop core scope");
    }
}

unsafe fn measure_core(
    core: Cap<PmuContext>,
    thread: Cap<PmuContext>,
    port: Cap<Endpoint>,
    count: usize,
) {
    // SAFETY: The root thread exclusively holds two contexts and an IPC buffer.
    // Worker threads remain active.
    unsafe {
        cap::pmu_start(core).expect("start core counters");
        assert_eq!(cap::pmu_start(thread), Err(Error::ResourceBusy));
        let mut before = [EMPTY; EVENTS.len()];
        let mut after = [EMPTY; EVENTS.len()];
        assert_eq!(cap::pmu_read(core, &mut before), Ok(count));
        work(WORK);
        assert_eq!(cap::pmu_read(core, &mut after), Ok(count));
        assert!(after[0].count > before[0].count);
        ipc::call1_0(port.erase(), MessageInfo::new(0, 1), WORK);
        cap::pmu_stop(core).expect("stop core counters");
        assert_eq!(cap::pmu_read(core, &mut before), Ok(count));
        assert!(before[0].count > after[0].count);
        assert_eq!(cap::pmu_read(core, &mut after), Ok(count));
        assert_eq!(before, after);
    }
}

// When programmable counter slots are insufficient, retry the same workload in batches.
unsafe fn report_remaining(
    control: Cap<PmuControl>,
    thread: Cap<PmuContext>,
    core: Cap<PmuContext>,
    scope: &PmuScope,
    port: Cap<Endpoint>,
    supported: &[PmuEvent],
    capacity: usize,
) {
    let mut group = [CYCLES; EVENTS.len()];
    // When there are extra slots, retain retired instructions as the denominator
    // within the same measurement.
    let include_instructions = capacity > 2 && supported.contains(&INSTRUCTIONS);
    let prefix = if include_instructions {
        group[1] = INSTRUCTIONS;
        2
    } else {
        1
    };
    let message = MessageInfo::new(0, 1);
    for batch in supported[capacity..].chunks(capacity - prefix) {
        let len = prefix + batch.len();
        group[prefix..len].copy_from_slice(batch);
        let mut counts = [EMPTY; EVENTS.len()];
        // SAFETY: Both contexts have stopped. The root thread holds the control capability and the
        // worker thread's entry resource.
        unsafe {
            cap::pmu_configure(control, thread, scope, &group[..len])
                .expect("configure next thread event group");
            cap::pmu_start(thread).expect("start next thread event group");
            ipc::call1_0(port.erase(), message, WORK);
            ipc::call1_0(port.erase(), message, WORK);
            cap::pmu_stop(thread).expect("stop next thread event group");
            assert_eq!(cap::pmu_read(thread, &mut counts), Ok(len));
            report("worker thread (EL0, repeated workload)", &counts[..len]);

            cap::pmu_configure(control, core, &PmuScope::Core, &group[..len])
                .expect("configure next core event group");
            measure_core(core, thread, port, len);
            assert_eq!(cap::pmu_read(core, &mut counts), Ok(len));
            report("CPU (EL0 + EL1, repeated workload)", &counts[..len]);
        }
    }
}

const fn event_name(event: PmuEvent) -> &'static str {
    match event {
        PmuEvent::CPU_CYCLES => "cycles",
        PmuEvent::INST_RETIRED => "instructions",
        PmuEvent::BR_MIS_PRED => "branch-misses",
        PmuEvent::L1I_CACHE_REFILL => "L1-icache-refills",
        PmuEvent::L1D_CACHE_REFILL => "L1-dcache-refills",
        PmuEvent::LL_CACHE_MISS => "LL-cache-misses",
        PmuEvent::DTLB_WALK => "dTLB-walks",
        _ => unreachable!(),
    }
}

fn report(scope: &str, counts: &[PmuCount]) {
    let cycles = counts.iter().find(|entry| entry.event == CYCLES).map_or(0, |entry| entry.count);
    let instructions =
        counts.iter().find(|entry| entry.event == INSTRUCTIONS).map_or(0, |entry| entry.count);
    qruntime::println!();
    qruntime::println!(" Performance counter stats for {scope}:");
    for entry in counts {
        let name = event_name(entry.event);
        let absolute = entry.count;
        let (divisor, scale, unit) = match entry.event {
            PmuEvent::CPU_CYCLES => (0, 0, ""),
            PmuEvent::INST_RETIRED => (cycles, 100, "insn per cycle"),
            PmuEvent::BR_MIS_PRED | PmuEvent::LL_CACHE_MISS => {
                (instructions, 100_000, "misses per 1K insn")
            },
            PmuEvent::L1I_CACHE_REFILL | PmuEvent::L1D_CACHE_REFILL => {
                (instructions, 100_000, "refills per 1K insn")
            },
            PmuEvent::DTLB_WALK => (instructions, 100_000, "walks per 1K insn"),
            _ => unreachable!(),
        };
        if divisor == 0 {
            qruntime::println!("  {absolute:>16}  {name}");
        } else {
            let ratio = u128::from(absolute) * scale / u128::from(divisor);
            qruntime::println!(
                "  {absolute:>16}  {name:<18} # {}.{:02} {unit}",
                ratio / 100,
                ratio % 100
            );
        }
    }
}

fn report_unavailable(boot: &RootBootInfo) {
    if EVENTS.iter().all(|&event| boot.has_pmu_event(event)) {
        return;
    }
    qruntime::println!();
    qruntime::println!(" Events unavailable on this CPU:");
    for event in EVENTS.into_iter().filter(|&event| !boot.has_pmu_event(event)) {
        qruntime::println!("  {:>16}  {}", "<not supported>", event_name(event));
    }
}

fn serve(argument: u64) -> ! {
    // SAFETY: The root thread keeps arguments and capabilities alive. Each measurement
    // request has a reply path.
    unsafe {
        let args = &*(argument as *const WorkerArgs);
        let endpoint = args.endpoint.into();
        let (_, _, mut iterations) = ipc::recv_call1(endpoint, args.reply);
        let response = MessageInfo::new(0, 0);
        loop {
            work(iterations);
            (_, _, iterations) = ipc::reply0_recv_call1(endpoint, response, args.reply);
        }
    }
}

fn work(iterations: u64) {
    let mut state = 1usize;
    let mut sum = 0u64;
    let data = (&raw const DATA).cast::<u64>();
    for _ in 0..iterations {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let index = (state & (LINES - 1)) * (LINE_BYTES / size_of::<u64>());
        // SAFETY: The index lies within this core's BSS array. User threads only read the array.
        let value = unsafe { data.add(index).read_volatile() };
        if state & (1 << 31) != 0 {
            sum = black_box(sum.wrapping_add(value));
        }
    }
    black_box(sum);
}
