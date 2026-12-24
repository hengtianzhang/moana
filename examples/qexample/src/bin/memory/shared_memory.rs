//! Exchange values around a ring of cores using shared RAM and SGI 14.
//!
//! Each core writes its own slot and signals the next core to read it. Start at least two cores,
//! reserve SGI 14 and zero the exchange area in the first shared memory region.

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
    // SAFETY: Example startup configuration provides each core with a shared memory segment
    // initialized to zero, with SGI 14 dedicated exclusively for this exchange.
    unsafe { exchange() };
}

unsafe fn exchange() {
    // SAFETY: The root thread exclusively holds the capability slot and page table for this core.
    // Shared access is mediated through atomic-word operations on jointly mapped regions.
    unsafe {
        let mut setup = Setup::new(boot_info(), qruntime::first_free_slot());
        let cpus = setup.info.cpu_count;
        assert!(cpus >= 2, "shared_memory requires at least two CPUs");
        let cpu = u64::from(setup.info.cpuid);
        // Per-core sends data to the next core, while simultaneously receiving data
        // written by the previous core.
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
        let outgoing = 0x1000 + cpu;
        own.store(outgoing, Ordering::Release);
        qruntime::println!(
            "CPU{cpu}: Wrote {outgoing:#x} to shared RAM; notify CPU{next} with SGI {SGI}"
        );
        arrive(online, cpus);
        cap::ipi_signal(send);
        assert_eq!(cap::wait(notification).value(), BADGE);
        let payload = remote.load(Ordering::Acquire);
        assert_eq!(payload, 0x1000 + prev);
        cap::irq_handler_ack(handler).expect("ack data SGI");

        // Before the next round begins, ensure that each receiving core has re-enabled interrupts.
        arrive(acknowledged, cpus);
        cap::ipi_signal(send);
        assert_eq!(cap::wait(notification).value(), BADGE);
        cap::irq_handler_ack(handler).expect("ack confirmation SGI");
        qruntime::println!(
            "CPU{cpu}: Received the interrupt and read CPU{prev}'s value {payload:#x} from RAM"
        );
    }
}

fn arrive(count: &AtomicU64, cpus: u64) {
    count.fetch_add(1, Ordering::AcqRel);
    while count.load(Ordering::Acquire) != cpus {
        sched::yield_budget();
    }
}
