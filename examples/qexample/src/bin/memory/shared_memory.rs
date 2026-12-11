//! 演示各核将同一段共享 RAM 映射到自己的地址空间。
//!
//! 每核向下一核写入数据，并用 SGI 通知对方读取。
//! 启动配置须预留 SGI 14，至少启动两个核，并将交换区放在首个共享内存表项。
//! 交换区须初始为零。

#![no_std]
#![cfg_attr(not(test), no_main)]
#![feature(const_trait_impl, integer_widen_truncate)]

use core::ptr;
use core::sync::atomic::{AtomicU64, Ordering};

use moana_std::boot::{BootMemoryKind, InitialCap};
use moana_std::cap::{self, Cap, CapData, CapRights, IpiNumber, ObjectType, VmAttributes};
use moana_std::ipc::{Badge, MessageInfo};
use moana_std::moa::sizes::Sizes;
use moana_std::sched;
use qsupport::{Setup, boot_info};

const BASE: usize = usize::SZ_32M;
const SGI: u64 = 14;
const BADGE: u64 = 1;

#[moana_std::main]
fn main() {
    // SAFETY: 示例启动配置为各核提供同一段初始为零的共享内存，SGI 14 专用于此交换。
    let (size, sender, received) = unsafe { exchange() };
    qruntime::print_in_cpu_order(|| {
        qruntime::println!(
            "CPU{}: read {received:#x} from CPU{sender} in {size} bytes of shared RAM; acknowledged its SGI",
            qruntime::cpuid()
        );
    });
}

unsafe fn exchange() -> (u64, u64, u64) {
    // SAFETY: 根线程独占本核的能力槽和页表。共享协议只经原子字访问共同映射。
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let cpus = setup.info.cpu_count;
        assert!(cpus >= 2, "shared_memory requires at least two CPUs");
        let cpu = u64::from(setup.info.cpuid);
        // 每核发给下一核，同时接收上一核写入的数据。
        let next = (cpu + 1) % cpus;
        let prev = (cpu + cpus - 1) % cpus;
        let region = setup
            .memory
            .iter()
            .find(|region| region.kind == BootMemoryKind::Shared)
            .expect("dedicated shared RAM before console region");
        let size = region.range.end.value() - region.range.start.value();
        let count = size / u64::SZ_4K;
        let first = setup.slots(count);
        cap::untyped_retype(
            Cap::from(region.slot),
            ObjectType::Page4K,
            0,
            &setup.root,
            first,
            count,
            0,
        )
        .expect("retype shared pages");
        for page in 0..count {
            setup.map(
                Cap::from(first + page),
                Setup::vspace(),
                BASE as u64 + page * u64::SZ_4K,
                CapRights::READ | CapRights::WRITE,
                VmAttributes::UXN,
            );
        }

        let notification = setup.object(ObjectType::Notification, 0);
        let handler = setup.object(ObjectType::IrqHandler, 0);
        let send = setup.object(ObjectType::IpiSignal, 0);
        let irq = Cap::from(InitialCap::IrqControl.value());
        let sender = setup.slots(1);
        cap::cnode_mint(
            &setup.path(sender),
            &setup.path(notification.value()),
            CapRights::WRITE,
            CapData::badge(Badge::from(BADGE)),
        )
        .expect("badge IRQ notification");
        cap::irq_control_configure_handler(irq, handler, SGI).expect("configure receive SGI");
        cap::irq_handler_set_notification(handler, Cap::from(sender)).expect("bind notification");
        cap::irq_handler_ack(handler).expect("enable SGI");

        let words = usize::try_from(cpus.div_ceil(u64::from(u64::BITS))).unwrap();
        let mut mask = [0; MessageInfo::MAX_MRS.truncate::<u16>() as usize - 1];
        let target = usize::try_from(next).unwrap();
        mask[target / u64::BITS as usize] = 1 << (target % u64::BITS as usize);
        cap::irq_control_configure_ipi_signal(
            irq,
            send,
            IpiNumber::try_from(SGI).unwrap(),
            &mask[..words],
        )
        .expect("target next CPU");

        let word = |index| {
            &*ptr::with_exposed_provenance::<AtomicU64>(
                BASE + usize::try_from(index).unwrap() * size_of::<AtomicU64>(),
            )
        };
        assert!((cpus + 2) * size_of::<AtomicU64>() as u64 <= size);
        let online = word(0);
        let acknowledged = word(1);
        let own = word(cpu + 2);
        let remote = word(prev + 2);
        own.store(0x1000 + cpu, Ordering::Release);
        arrive(online, cpus);
        cap::ipi_signal(send);
        assert_eq!(cap::wait(notification).value(), BADGE);
        let payload = remote.load(Ordering::Acquire);
        assert_eq!(payload, 0x1000 + prev);
        cap::irq_handler_ack(handler).expect("ack data SGI");

        // 下一轮开始前确保每个接收核都重新使能了中断。
        arrive(acknowledged, cpus);
        cap::ipi_signal(send);
        assert_eq!(cap::wait(notification).value(), BADGE);
        cap::irq_handler_ack(handler).expect("ack confirmation SGI");
        (size, prev, payload)
    }
}

fn arrive(count: &AtomicU64, cpus: u64) {
    count.fetch_add(1, Ordering::AcqRel);
    while count.load(Ordering::Acquire) != cpus {
        sched::yield_budget();
    }
}
