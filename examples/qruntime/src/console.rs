//! Root task constructors and destructors and the output interface for this core.

use core::fmt;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use moana_std::boot::InitialCap;
use moana_std::cap::{self, Cap, IpiSignal};
use moana_std::moa::sync::InitOnce;
use moana_std::{ipc, sched};
use qsupport::{Setup, boot_info};

use super::ring::{Buffer, Ring};
use super::server;
use super::setup::{self, CONSOLE_BASE, ring_address};

static CLIENT: InitOnce<Client> = InitOnce::uninit();
static INITIALIZED: AtomicBool = AtomicBool::new(false);

static PRINT_ROUND: AtomicU32 = AtomicU32::new(0);

#[used]
#[cfg_attr(
    all(target_arch = "aarch64", target_os = "none", target_abi = ""),
    unsafe(link_section = ".init_array.100")
)]
static QEMU_RUNTIME_INIT: unsafe extern "C" fn() = initialize;

#[used]
#[cfg_attr(
    all(target_arch = "aarch64", target_os = "none", target_abi = ""),
    unsafe(link_section = ".fini_array.0")
)]
static QEMU_RUNTIME_FINI: extern "C" fn() = finish;

#[repr(C)]
struct Control {
    ready: AtomicBool,
    skip_shutdown: AtomicBool,
    finished: AtomicU32,
    print_arrived: AtomicU32,
    print_turn: AtomicU32,
}

struct Client {
    control: &'static Control,
    ring: &'static Ring,
    sender: Cap<IpiSignal>,
    cpuid: u32,
    cpu_count: u32,
    first_free_slot: u64,
}

/// Called by the startup construction table.
///
/// # Safety
///
/// Called once by this core's root thread at startup. The entry parameters and startup capability
/// must satisfy the configuration contract specified in the crate documentation.
unsafe extern "C" fn initialize() {
    // SAFETY: The entry parameter of the core root task points to a valid RootBootInfo.
    let info = unsafe { boot_info() };
    let cpu_count = u32::try_from(info.cpu_count).expect("QEMU CPU count");
    assert!(info.cpuid < cpu_count, "QEMU logical CPU index");
    // SAFETY: The constructor runs on the root thread, exclusively holding the initial
    // capability and IPC buffer.
    let mut resources = unsafe {
        ipc::set_ipc_buffer(info.ipc_buffer);
        Setup::new(info, info.first_free_slot)
    };
    // SAFETY: The boot configuration reserves the output buffer, window and
    // SGI for the serial runtime.
    let sender = unsafe {
        setup::map_shared(&mut resources, info.cpuid as usize, cpu_count as usize);
        setup::sender(&mut resources, cpu_count as usize)
    };
    // SAFETY: The shared region is mapped, and the shared control region and each ring are
    // initially zero, coordinated via atomic operations.
    let (control, ring) = unsafe {
        (&*(CONSOLE_BASE as *const Control), &*(ring_address(info.cpuid as usize) as *const Ring))
    };
    if info.cpuid == 0 {
        // SAFETY: CPU0 has mapped all record rings and exclusively claims the UART and receive end.
        unsafe { server::start(&mut resources, cpu_count as usize, sender) };
        control.ready.store(true, Ordering::Release);
    } else {
        while !control.ready.load(Ordering::Acquire) {
            sched::yield_budget();
        }
    }
    // SAFETY: This core executes the constructor once, and the initial client object
    // has not yet been published.
    unsafe {
        CLIENT.set(Client {
            control,
            ring,
            sender,
            cpuid: info.cpuid,
            cpu_count,
            first_free_slot: resources.next_slot(),
        });
    }
    INITIALIZED.store(true, Ordering::Release);
}

fn client() -> &'static Client {
    assert!(INITIALIZED.load(Ordering::Acquire), "QEMU runtime constructor has not run");
    // SAFETY: On acquisition, after the initialization publication, the CLIENT remains valid and is
    // no longer modified.
    unsafe { CLIENT.get_ref() }
}

/// Returns the logical CPU number of this core.
pub fn cpuid() -> u32 {
    client().cpuid
}

/// Return the first slot after the initial empty slot occupied by the runtime.
pub fn first_free_slot() -> u64 {
    client().first_free_slot
}

/// Returns the number of records discarded by this core due to buffer full or writer contention.
pub fn dropped() -> u32 {
    client().ring.dropped()
}

/// Wait for the UART to write the records submitted by this core prior to the call.
pub fn flush() {
    let ring = client().ring;
    let wanted = ring.head();
    while ring.tail().wrapping_sub(wanted) >= 1 << (u32::BITS - 1) {
        sched::yield_budget();
    }
}

/// After all root tasks have arrived, execute the print callbacks per logical core according to
/// logical core ID.
/// The callback output on per-core is written to UART before the next core is scheduled.
/// The root thread on each core must be invoked in the same order.
pub fn print_in_cpu_order(print: impl FnOnce()) {
    let client = client();
    let control = client.control;
    let round = PRINT_ROUND.fetch_add(1, Ordering::Relaxed);
    let first = round.wrapping_mul(client.cpu_count);
    let end = first.wrapping_add(client.cpu_count);
    let turn = first.wrapping_add(client.cpuid);

    control.print_arrived.fetch_add(1, Ordering::AcqRel);
    while control.print_arrived.load(Ordering::Acquire).wrapping_sub(end) >= 1 << (u32::BITS - 1) {
        sched::yield_budget();
    }
    while control.print_turn.load(Ordering::Acquire) != turn {
        sched::yield_budget();
    }
    print();
    flush();
    control.print_turn.store(turn.wrapping_add(1), Ordering::Release);
}

/// Shut down the current run. A call from any core before the root task returns is sufficient. Each
/// core's destructor still completes before this core outputs, then proceeds
/// to its own exit callback.
pub fn skip_auto_shutdown() {
    client().control.skip_shutdown.store(true, Ordering::Release);
}

/// The runtime library destructor runs after the application destructor, and CPU0 and all other
/// cores finish output before shutdown.
extern "C" fn finish() {
    let client = client();
    flush();
    let control = client.control;
    control.finished.fetch_add(1, Ordering::AcqRel);
    loop {
        // First read the convergence progress to ensure all cores see the settings
        // posted before destruction.
        let finished = control.finished.load(Ordering::Acquire);
        if control.skip_shutdown.load(Ordering::Acquire) {
            return;
        }
        if finished == client.cpu_count {
            break;
        }
        sched::yield_budget();
    }
    if client.cpuid == 0 {
        // SAFETY: The constructor of CPU0 has started the serial port service.
        unsafe { server::flush_uart() };
        // SAFETY: All cores have submitted outputs and entered termination flow. CPU0 holds the
        // startup power capability.
        unsafe { cap::system_off(Cap::from(InitialCap::PowerControl.value())) }
            .expect("power off QEMU");
    }
    // SAFETY: The root task has completed and CPU0 is shutting down.
    unsafe { cap::tcb_suspend(Cap::from(InitialCap::RootTcb.value())) }
        .expect("suspend QEMU root task");
    unreachable!("the completed QEMU root task was resumed")
}

/// Submit a formatted record to this core's ring, truncating at UTF-8 boundaries if the record
/// length exceeds the limit.
#[doc(hidden)]
pub fn __write(args: fmt::Arguments<'_>) {
    let client = client();
    let mut buffer = Buffer::new();
    let _ = fmt::write(&mut buffer, args);
    if client.ring.push(buffer.bytes()) {
        // SAFETY: The constructor configures the SGI capability to be sent only to CPU0.
        unsafe { cap::ipi_signal(client.sender) };
    }
}
