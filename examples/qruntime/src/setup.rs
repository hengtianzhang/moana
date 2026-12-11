//! 建立每核共享映射，在 CPU0 安装中断和服务线程。

use core::{ptr, slice};

use moana_std::boot::{BootMemory, BootMemoryKind, InitialCap, RootBootInfo};
use moana_std::cap::{
    self, CAP_ADDRESS_BITS, Cap, CapData, CapPath, CapRights, Error, Frame, IpiNumber, IpiSignal,
    IrqHandler, Notification, ObjectType, Priority, SchedContextFlags, SchedParams, TcbConfig,
    Untyped, UntypedOp, VSpace, VmAttributes,
};
use moana_std::ipc::{self, Badge, MessageInfo};
use moana_std::moa::sizes::Sizes;
use moana_std::moa::time::{NSEC_PER_MSEC, TimeNs};

pub(super) const UART_PHYS: u64 = 0x0900_0000;
pub(super) const UART_INTID: u64 = 33;
const SGI: u64 = 15;

const PAGE_SIZE: usize = usize::SZ_4K;
pub(super) const CONSOLE_BASE: usize = usize::SZ_1G;
pub(super) const UART_BASE: usize = CONSOLE_BASE - PAGE_SIZE;
const STACK_BYTES: usize = usize::SZ_16K;
const STACK_BASE: usize = UART_BASE - STACK_BYTES;

const RING_BYTES: usize = usize::SZ_16K;
const RING_PAGES: usize = RING_BYTES / PAGE_SIZE;

pub(super) const SGI_BADGE: u64 = 1;
pub(super) const UART_BADGE: u64 = 1 << 1;

pub(super) struct Setup<'a> {
    regions: &'a [BootMemory],
    private: Cap<Untyped>,
    cnode: CapPath,
    vspace: Cap<VSpace>,
    next: u64,
    slots: u64,
}

impl<'a> Setup<'a> {
    /// 调用者是根线程，独占启动能力及 IPC buffer。
    pub(super) unsafe fn new(info: &'a RootBootInfo) -> Self {
        let address = ptr::from_ref(info).addr() + info.memory.offset as usize;
        // SAFETY: 内核提供有效的启动尾表及已绑定的 IPC buffer。
        let regions: &[BootMemory] = unsafe {
            ipc::set_ipc_buffer(info.ipc_buffer);
            slice::from_raw_parts(ptr::with_exposed_provenance(address), info.memory.count as usize)
        };
        let ram = regions
            .iter()
            .filter(|region| region.kind == BootMemoryKind::Private)
            .max_by_key(|region| region.range.end.value() - region.range.start.value())
            .expect("QEMU runtime requires private RAM");
        Self {
            regions,
            private: Cap::from(ram.slot),
            cnode: CapPath { root: Cap::from(InitialCap::RootCNode.value()), index: 0, depth: 0 },
            vspace: Cap::from(InitialCap::RootVSpace.value()),
            next: info.first_free_slot,
            slots: 1 << info.cnode_radix,
        }
    }

    pub(super) fn map_shared(&mut self, cpuid: usize, cpu_count: usize) {
        let bytes = PAGE_SIZE + cpu_count * RING_BYTES;
        let mut shared = self.regions.iter().filter(|region| {
            region.kind == BootMemoryKind::Shared
                && region.range.end.value() - region.range.start.value() == bytes as u64
        });
        let ram = Cap::from(shared.next().expect("QEMU console shared RAM").slot);
        assert!(shared.next().is_none(), "ambiguous QEMU console shared RAM");

        let control = self.retype(ram, ObjectType::Page4K, 0, 1);
        self.map(Cap::from(control), CONSOLE_BASE);
        if cpuid != 0 {
            // 为前面的环派生一个子 Untyped，直接推进本核共享能力的游标。
            self.retype(ram, ObjectType::Untyped, (cpuid * RING_BYTES) as u64, 1);
        }
        let count = if cpuid == 0 { cpu_count * RING_PAGES } else { RING_PAGES };
        self.map_pages(ram, ring_address(cpuid), count as u64);
    }

    pub(super) fn map_uart(&mut self) {
        let uart = self
            .regions
            .iter()
            .find(|region| {
                region.kind == BootMemoryKind::Device && region.range.start.value() == UART_PHYS
            })
            .expect("CPU0 requires the QEMU PL011");
        self.map_pages(Cap::from(uart.slot), UART_BASE, 1);
    }

    pub(super) fn notification(&mut self) -> Cap<Notification> {
        Cap::from(self.object(ObjectType::Notification, 0))
    }

    pub(super) fn receiver(
        &mut self,
        notification: Cap<Notification>,
        intid: u64,
        badge: u64,
    ) -> Cap<IrqHandler> {
        let handler = Cap::from(self.object(ObjectType::IrqHandler, 0));
        let dest = self.take_slots(1);
        let path = |index| CapPath { root: self.cnode.root, index, depth: CAP_ADDRESS_BITS };
        // SAFETY: 根线程独占空槽与 IRQ 配置，通知能力及其派生由运行时保活。
        unsafe {
            cap::cnode_mint(
                &path(dest),
                &path(notification.value()),
                CapRights::WRITE,
                CapData::from(badge),
            )
            .expect("badge console notification");
            cap::irq_control_configure_handler(
                Cap::from(InitialCap::IrqControl.value()),
                handler,
                intid,
            )
            .expect("configure console interrupt");
            cap::irq_handler_set_notification(handler, Cap::from(dest))
                .expect("bind console interrupt");
            cap::irq_handler_ack(handler).expect("enable console interrupt");
        }
        handler
    }

    pub(super) fn sgi_receiver(&mut self, notification: Cap<Notification>) -> Cap<IrqHandler> {
        self.receiver(notification, SGI, SGI_BADGE)
    }

    pub(super) fn sender(&mut self, cpu_count: usize) -> Cap<IpiSignal> {
        let sender = Cap::from(self.object(ObjectType::IpiSignal, 0));
        let words = cpu_count.div_ceil(u64::BITS as usize);
        let mut mask = [0; MessageInfo::MAX_MRS.truncate::<u16>() as usize - 1];
        mask[0] = 1;
        // SAFETY: SGI 15 为 console 保留，掩码只选择逻辑 CPU0。
        unsafe {
            cap::irq_control_configure_ipi_signal(
                Cap::from(InitialCap::IrqControl.value()),
                sender,
                IpiNumber::try_from(SGI).expect("console SGI"),
                &mask[..words],
            )
            .expect("configure console IPI");
        }
        sender
    }

    pub(super) fn start_worker(&mut self, entry: fn() -> !) {
        self.map_pages(self.private, STACK_BASE, (STACK_BYTES / PAGE_SIZE) as u64);
        let tcb = Cap::from(self.object(ObjectType::Tcb, 0));
        let sched = Cap::from(self.object(ObjectType::SchedContext, 2));
        let fp = Cap::from(self.object(ObjectType::FpContext, 0));
        let timeslice = TimeNs::from(NSEC_PER_MSEC);
        // SAFETY: 栈、调度上下文和浮点上下文由工作线程独占。
        // 工作线程的中断操作使用寄存器，IPC buffer 保持禁用。
        unsafe {
            cap::tcb_configure(tcb, &TcbConfig {
                cnode: self.cnode.root,
                cnode_data: CapData::from(0),
                vspace: self.vspace,
                ipc_buffer: 0,
                buffer_frame: Cap::from(InitialCap::IpcBufferFrame.value()),
                sp: UART_BASE as u64,
                pc: entry as usize as u64,
                arg0: 0,
            })
            .expect("configure console worker");
            cap::tcb_set_priority(tcb, Cap::from(InitialCap::RootTcb.value()), Priority::MAX)
                .expect("set console worker priority");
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
            .expect("configure console worker budget");
            cap::sched_context_bind(sched, tcb.into()).expect("bind console worker budget");
            cap::fp_context_bind(fp, tcb).expect("bind console worker FP context");
            cap::tcb_resume(tcb).expect("start console worker");
        }
    }

    pub(super) const fn next(&self) -> u64 {
        self.next
    }

    fn take_slots(&mut self, count: u64) -> u64 {
        let start = self.next;
        self.next += count;
        assert!(self.next <= self.slots, "QEMU runtime ran out of capability slots");
        start
    }

    fn object(&mut self, kind: ObjectType, arg: u64) -> u64 {
        self.retype(self.private, kind, arg, 1)
    }

    fn retype(&mut self, ram: Cap<Untyped>, kind: ObjectType, arg: u64, count: u64) -> u64 {
        let first = self.take_slots(count);
        // SAFETY: 初始化期间根线程独占分配游标和能力槽。
        unsafe { cap::untyped_retype(ram, kind, arg, &self.cnode, first, count, 0) }
            .expect("allocate QEMU runtime object");
        first
    }

    fn map_pages(&mut self, ram: Cap<Untyped>, mut address: usize, mut count: u64) {
        while count != 0 {
            let batch = count.min(UntypedOp::MAX_OBJECTS);
            let first = self.retype(ram, ObjectType::Page4K, 0, batch);
            for slot in first..first + batch {
                self.map(Cap::from(slot), address);
                address += PAGE_SIZE;
            }
            count -= batch;
        }
    }

    fn map(&mut self, frame: Cap<Frame>, address: usize) {
        let address = address as u64;
        // SAFETY: QEMU 示例在固定的 console 窗口预留虚拟地址。
        unsafe {
            loop {
                match cap::page_map(
                    frame,
                    self.vspace,
                    address,
                    CapRights::READ | CapRights::WRITE,
                    VmAttributes::UXN,
                ) {
                    Ok(()) => break,
                    Err(Error::FailedLookup { .. }) => {
                        let table = Cap::from(self.object(ObjectType::PageTable, 0));
                        cap::page_table_map(table, self.vspace, address)
                            .expect("map QEMU runtime page table");
                    },
                    Err(error) => panic!("map QEMU runtime frame: {error}"),
                }
            }
        }
    }
}

pub(super) const fn ring_address(cpuid: usize) -> usize {
    CONSOLE_BASE + PAGE_SIZE + cpuid * RING_BYTES
}
