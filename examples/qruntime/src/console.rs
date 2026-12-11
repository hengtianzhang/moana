//! 根任务的构造与析构函数，以及本核输出接口。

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

/// 供启动构造表调用。
///
/// # Safety
/// 由本核根线程在启动时调用一次。入口参数和启动能力须满足 crate 文档中的配置契约。
unsafe extern "C" fn initialize() {
    // SAFETY: 本核根任务的入口参数指向有效的 RootBootInfo。
    let info = unsafe { boot_info() };
    let cpu_count = u32::try_from(info.cpu_count).expect("QEMU CPU count");
    assert!(info.cpuid < cpu_count, "QEMU logical CPU index");
    // SAFETY: 构造函数在根线程上执行，独占初始能力及 IPC buffer。
    let mut resources = unsafe {
        ipc::set_ipc_buffer(info.ipc_buffer);
        Setup::new(info, info.first_free_slot)
    };
    // SAFETY: 启动配置保留了输出缓冲区、窗口和串口运行时的 SGI。
    let sender = unsafe {
        setup::map_shared(&mut resources, info.cpuid as usize, cpu_count as usize);
        setup::sender(&mut resources, cpu_count as usize)
    };
    // SAFETY: 共享区已映射，共享控制区和各环初始为零，依靠原子操作协作。
    let (control, ring) = unsafe {
        (&*(CONSOLE_BASE as *const Control), &*(ring_address(info.cpuid as usize) as *const Ring))
    };
    if info.cpuid == 0 {
        // SAFETY: CPU0 已映射所有记录环，并独占串口和接收端。
        unsafe { server::start(&mut resources, cpu_count as usize, sender) };
        control.ready.store(true, Ordering::Release);
    } else {
        while !control.ready.load(Ordering::Acquire) {
            sched::yield_budget();
        }
    }
    // SAFETY: 本核只执行一次构造函数，初始客户端对象仍未发布。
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
    // SAFETY: Acquire 看到初始化发布后，CLIENT 保持有效且不再修改。
    unsafe { CLIENT.get_ref() }
}

/// 返回本核的逻辑 CPU 编号。
pub fn cpuid() -> u32 {
    client().cpuid
}

/// 返回运行时占用初始空槽之后的首个槽位。
pub fn first_free_slot() -> u64 {
    client().first_free_slot
}

/// 返回本核因缓冲区满或写者竞争而丢弃的记录数。
pub fn dropped() -> u32 {
    client().ring.dropped()
}

/// 等待调用前本核提交的记录写进 UART。
pub fn flush() {
    let ring = client().ring;
    let wanted = ring.head();
    while ring.tail().wrapping_sub(wanted) >= 1 << (u32::BITS - 1) {
        sched::yield_budget();
    }
}

/// 等所有根任务到达后，按逻辑核号执行各核的打印回调。
/// 每核的回调输出写入 UART 后才轮到下一核。
/// 各核的根线程须按相同顺序调用。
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

/// 关闭本次运行的自动关机。任一核在根任务返回前调用即可。
/// 各核的析构仍刷完本核输出，随后进入各自的退出回调。
pub fn skip_auto_shutdown() {
    client().control.skip_shutdown.store(true, Ordering::Release);
}

/// 运行库的析构在应用析构之后执行，CPU0 等所有核刷完输出再关机。
extern "C" fn finish() {
    let client = client();
    flush();
    let control = client.control;
    control.finished.fetch_add(1, Ordering::AcqRel);
    loop {
        // 先读取会合进度，使各核在进入析构前发布的设置均可见。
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
        // SAFETY: CPU0 的构造函数已启动串口服务。
        unsafe { server::flush_uart() };
        // SAFETY: 各核均已提交输出并进入结束流程，CPU0 持有启动电源能力。
        unsafe { cap::system_off(Cap::from(InitialCap::PowerControl.value())) }
            .expect("power off QEMU");
    }
    // SAFETY: 当前根任务已完成，由 CPU0 关机。
    unsafe { cap::tcb_suspend(Cap::from(InitialCap::RootTcb.value())) }
        .expect("suspend QEMU root task");
    unreachable!("the completed QEMU root task was resumed")
}

/// 向本核环提交一条格式化记录，超出记录长度时按 UTF-8 边界截断。
#[doc(hidden)]
pub fn __write(args: fmt::Arguments<'_>) {
    let client = client();
    let mut buffer = Buffer::new();
    let _ = fmt::write(&mut buffer, args);
    if client.ring.push(buffer.bytes()) {
        // SAFETY: 构造函数配置了只发往 CPU0 的 SGI 能力。
        unsafe { cap::ipi_signal(client.sender) };
    }
}
