//! 建立串口运行时的共享映射、通知与服务线程。

use moana_std::boot::{BootMemoryKind, InitialCap};
use moana_std::cap::{
    self, Cap, CapRights, IpiNumber, IpiSignal, IrqHandler, Notification, ObjectType, Priority,
    VmAttributes,
};
use moana_std::ipc::MessageInfo;
use moana_std::moa::sizes::Sizes;
use qsupport::Setup;

const UART_PHYS: u64 = 0x0900_0000;
pub(super) const UART_INTID: u64 = 33;
pub(super) const SGI: u64 = 15;

const PAGE_SIZE: usize = usize::SZ_4K;
pub(super) const CONSOLE_BASE: usize = usize::SZ_1G;
pub(super) const UART_BASE: usize = CONSOLE_BASE - PAGE_SIZE;
const STACK_BYTES: usize = usize::SZ_16K;
const STACK_BASE: usize = UART_BASE - STACK_BYTES;

const RING_BYTES: usize = usize::SZ_16K;
const RING_PAGES: usize = RING_BYTES / PAGE_SIZE;

pub(super) const SGI_BADGE: u64 = 1;
pub(super) const UART_BADGE: u64 = 1 << 1;

pub(super) unsafe fn map_shared(setup: &mut Setup, cpuid: usize, cpu_count: usize) {
    let bytes = PAGE_SIZE + cpu_count * RING_BYTES;
    let mut shared = setup.memory.iter().filter(|region| {
        region.kind == BootMemoryKind::Shared
            && region.range.end.value() - region.range.start.value() == bytes as u64
    });
    let ram = Cap::from(shared.next().expect("QEMU console shared RAM").slot);
    assert!(shared.next().is_none(), "ambiguous QEMU console shared RAM");

    // SAFETY: 启动配置为控制页和输出环保留了共享 RAM 与固定虚拟地址区间。
    unsafe {
        setup.map_pages(ram, CONSOLE_BASE as u64, 1, VmAttributes::UXN);
        if cpuid != 0 {
            // 为前面的环派生一个子 Untyped，直接推进本核共享能力的游标。
            setup.retype(ram, ObjectType::Untyped, (cpuid * RING_BYTES) as u64, 1);
        }
        let count = if cpuid == 0 { cpu_count * RING_PAGES } else { RING_PAGES };
        setup.map_pages(ram, ring_address(cpuid) as u64, count as u64, VmAttributes::UXN);
    }
}

pub(super) unsafe fn map_uart(setup: &mut Setup) {
    let uart = setup
        .memory
        .iter()
        .find(|region| {
            region.kind == BootMemoryKind::Device && region.range.start.value() == UART_PHYS
        })
        .expect("CPU0 requires the QEMU PL011");
    // SAFETY: CPU0 独占 PL011，串口窗口仍为空。
    unsafe {
        setup.map_pages(Cap::from(uart.slot), UART_BASE as u64, 1, VmAttributes::DEVICE);
    }
}

pub(super) unsafe fn receiver(
    setup: &mut Setup,
    notification: Cap<Notification>,
    intid: u64,
    badge: u64,
) -> Cap<IrqHandler> {
    // SAFETY: 根线程独占 IRQ 配置，通知能力及其派生由运行时保活。
    unsafe {
        let handler = setup.object(ObjectType::IrqHandler, 0);
        let delivery = setup.badge(notification, CapRights::WRITE, badge);
        cap::irq_control_configure_handler(
            Cap::from(InitialCap::IrqControl.value()),
            handler,
            intid,
        )
        .expect("configure console interrupt");
        cap::irq_handler_set_notification(handler, delivery).expect("bind console interrupt");
        cap::irq_handler_ack(handler).expect("enable console interrupt");
        handler
    }
}

pub(super) unsafe fn sender(setup: &mut Setup, cpu_count: usize) -> Cap<IpiSignal> {
    let words = cpu_count.div_ceil(u64::BITS as usize);
    let mut mask = [0; MessageInfo::MAX_MRS.truncate::<u16>() as usize - 1];
    mask[0] = 1;
    // SAFETY: SGI 15 为 console 保留，掩码只选择逻辑 CPU0。
    unsafe {
        let sender = setup.object(ObjectType::IpiSignal, 0);
        cap::irq_control_configure_ipi_signal(
            Cap::from(InitialCap::IrqControl.value()),
            sender,
            IpiNumber::try_from(SGI).expect("console SGI"),
            &mask[..words],
        )
        .expect("configure console IPI");
        sender
    }
}

pub(super) unsafe fn start_worker(setup: &mut Setup, entry: fn() -> !) {
    // SAFETY: 栈、调度上下文和浮点上下文由工作线程独占。
    // 工作线程的中断操作使用寄存器，IPC buffer 保持禁用。
    unsafe {
        let config = setup.thread_config(
            STACK_BASE as u64,
            (STACK_BYTES / PAGE_SIZE) as u64,
            entry as *const () as u64,
            0,
        );
        let tcb = setup.object(ObjectType::Tcb, 0);
        cap::tcb_configure(tcb, &config).expect("configure console worker");
        cap::tcb_set_priority(tcb, Cap::from(InitialCap::RootTcb.value()), Priority::MAX)
            .expect("set console worker priority");
        setup.bind_timeslice(tcb);
        setup.bind_fp(tcb);
        cap::tcb_resume(tcb).expect("start console worker");
    }
}

pub(super) const fn ring_address(cpuid: usize) -> usize {
    CONSOLE_BASE + PAGE_SIZE + cpuid * RING_BYTES
}
