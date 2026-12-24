//! Initialize the physical LPI and ITS for `GICv3`.

use core::{iter, ptr};

use moa_align::{align_up, ceil_log2};
use moa_barrier::{cpu_relax, system_complete};
use moa_boot::{
    BootIts, FIRST_LPI, GICR_ENABLE_LPIS, GICR_PENDBASER, GICR_PROPBASER, GITS_BASER,
    GITS_BASER_COUNT, GITS_CBASER, GITS_CREADR, GITS_CTLR, GITS_CWRITER, GITS_ENABLE,
    GITS_QUIESCENT, GITS_TYPER, GicV3Config, IrqchipConfig, ItsCommand, PAGE_SIZE,
    its_hardware_collections,
};
use moa_mmio::{readl_relaxed, readq_relaxed, writel_relaxed, writeq_relaxed};
use moa_sizes::Sizes;
use moa_uapi::{PhysAddr, PhysRange};

use super::controller::{GICD_TYPER, GICR_CTLR, GICR_CTLR_RWP, GICR_TYPER};
use super::its_tables::{Baser, TableRam, VALID, program_base};
use crate::arch::clean_device_tables;
use crate::config::{ItsInstance, LoaderConfig};
use crate::drivers::irqchip::lpi_routes::{lpi_range, routes_for};
use crate::mmap::phys_to_device_virt;
use crate::tick::tick;

const GICR_ATTRIBUTES: u64 = (7 << 56) | (7 << 7) | (3 << 10);

const CBASER_ATTRIBUTES: u64 = (7 << 59) | (7 << 53) | (3 << 10);

const CMD_MAPD: u64 = 0x08;
const CMD_MAPTI: u64 = 0x0a;

struct Its {
    registers: usize,
    typer: u64,
    queue: u64,
    queue_bytes: u64,
    offset: u64,
}

impl Its {
    unsafe fn init<C: LoaderConfig>(
        registers: usize,
        ram: &mut TableRam<'_>,
        instance: usize,
    ) -> Self {
        // SAFETY: The primary core exclusively owns the ITS registers and
        // allocated hardware tables.
        unsafe {
            writel_relaxed(registers + GITS_CTLR, 0);
            wait::<C>("ITS quiescence", || {
                readl_relaxed(registers + GITS_CTLR) & GITS_QUIESCENT != 0
            });
            let typer = readq_relaxed(registers + GITS_TYPER);
            assert_ne!(typer & 1, 0, "ITS does not support physical LPIs");
            Self::init_basers::<C>(registers, typer, ram, instance);

            let restore_bytes = restore_bytes::<C>(typer, instance);
            let queue_bytes = align_up(restore_bytes + ItsCommand::BYTES, PAGE_SIZE);
            let queue = ram.allocate(queue_bytes, u64::SZ_64K, 1 << 52);
            clean_device_tables::<C>(&PhysRange::new(queue, queue + queue_bytes));
            let descriptor = VALID | queue | (queue_bytes / PAGE_SIZE - 1);
            program_base(registers + GITS_CBASER, descriptor, CBASER_ATTRIBUTES, 59);
            writeq_relaxed(registers + GITS_CWRITER, 0);
            system_complete();
            writel_relaxed(registers + GITS_CTLR, GITS_ENABLE);
            wait::<C>("ITS enable", || readl_relaxed(registers + GITS_CTLR) & GITS_ENABLE != 0);
            Self { registers, typer, queue, queue_bytes, offset: 0 }
        }
    }

    unsafe fn init_basers<C: LoaderConfig>(
        registers: usize,
        typer: u64,
        ram: &mut TableRam<'_>,
        instance: usize,
    ) {
        let ids = || {
            C::ITS.devices.iter().filter(move |dev| dev.its == instance).map(|dev| dev.device_id)
        };
        let max_device = u64::from(ids().max().unwrap());
        let device_bits = ((typer >> 13) & 31) + 1;
        assert!(max_device < 1 << device_bits, "DeviceID exceeds ITS width");
        let collections = C::CPU_MAP.len() as u64;
        let collection_bits = if typer & (1 << 36) == 0 { 16 } else { ((typer >> 32) & 15) + 1 };
        assert!(collections <= 1 << collection_bits, "CPU count exceeds ITS collection width");
        let hardware_collections = its_hardware_collections(typer) as u64;
        let mut devices = false;
        let mut interrupts = false;
        // SAFETY: The ITS is quiescent. The primary core has exclusive register access.
        unsafe {
            for index in 0..GITS_BASER_COUNT {
                let register = registers + GITS_BASER + index * size_of::<u64>();
                match (readq_relaxed(register) >> 56) & 7 {
                    1 => {
                        Baser::probe(register).install::<C>(ram, max_device + 1, ids(), true);
                        devices = true;
                    },
                    2 => panic!("ITS with a vPE table is not supported"),
                    4 => {
                        Baser::probe(register).install::<C>(ram, collections, iter::empty(), false);
                        interrupts = true;
                    },
                    0 => (),
                    _ => {
                        let descriptor = readq_relaxed(register) & ((7 << 56) | (31 << 48));
                        writeq_relaxed(register, descriptor);
                    },
                }
            }
        }
        assert!(
            devices && (interrupts || hardware_collections >= collections),
            "ITS lacks physical translation tables"
        );
    }

    unsafe fn submit<C: LoaderConfig>(&mut self, command: &ItsCommand) {
        let address = self.queue + self.offset;
        // SAFETY: The previous command has been consumed, and the loader holds exclusive access to
        // the queue write pointer.
        unsafe { ptr::copy_nonoverlapping(command, address as *mut ItsCommand, 1) };
        clean_device_tables::<C>(&PhysRange::new(address, address + ItsCommand::BYTES));
        self.offset = (self.offset + ItsCommand::BYTES) % self.queue_bytes;
        // SAFETY: This command has been written back to a consistent point.
        unsafe {
            writeq_relaxed(self.registers + GITS_CWRITER, self.offset);
            wait::<C>("ITS command", || {
                let reader = readq_relaxed(self.registers + GITS_CREADR);
                assert_eq!(reader & 1, 0, "ITS stalled at command offset {reader:#x}");
                reader == self.offset
            });
        }
    }

    unsafe fn map_devices<C: LoaderConfig>(&mut self, ram: &mut TableRam<'_>, index: usize) {
        let entry_bytes = ((self.typer >> 4) & 15) + 1;
        let event_bits = ((self.typer >> 8) & 31) + 1;
        for device in C::ITS.devices.iter().filter(|device| device.its == index) {
            let events = (u64::from(device.first_event) + device.targets.len() as u64)
                .max(2)
                .next_power_of_two();
            assert!(events <= 1 << event_bits, "EventID exceeds ITS width");
            let bytes = events * entry_bytes;
            // SAFETY: The event table is exclusively owned by the loader and is handed over to ITS
            // after being written back.
            unsafe {
                let address = ram.allocate(bytes, u64::SZ_256, 1 << 52);
                clean_device_tables::<C>(&PhysRange::new(address, address + bytes));
                let command = CMD_MAPD | (u64::from(device.device_id) << 32);
                self.submit::<C>(&ItsCommand::new(
                    command,
                    u64::from(events.ilog2() - 1),
                    VALID | address,
                ));
            }
        }
    }

    unsafe fn map_events<C: LoaderConfig>(&mut self, gic: &GicV3Config, index: usize) {
        for (cpu, redist) in gic.redistributors()[..C::CPU_MAP.len()].iter().enumerate() {
            let mut routes =
                routes_for(&C::ITS, cpu).filter(|(device, ..)| device.its == index).peekable();
            if routes.peek().is_none() {
                continue;
            }
            let collection = cpu as u64;
            // SAFETY: The redistributor has LPIs enabled. The loader exclusively
            // owns the ITS command queue.
            unsafe {
                let target = collection_target(self.typer, redist.start);
                self.submit::<C>(&ItsCommand::map_collection(collection, target));
                for (device, vector, intid) in routes {
                    let event = device.first_event + vector;
                    let command = CMD_MAPTI | (u64::from(device.device_id) << 32);
                    self.submit::<C>(&ItsCommand::new(
                        command,
                        u64::from(intid) << 32 | u64::from(event),
                        collection,
                    ));
                }
                self.submit::<C>(&ItsCommand::invalidate_collection(collection));
                self.submit::<C>(&ItsCommand::sync(target));
            }
        }
    }

    unsafe fn prepare_restore<C: LoaderConfig>(&self, gic: &GicV3Config, instance: usize) {
        let mut offset = 0;
        for cpu in internal_targets::<C>(self.typer, instance) {
            // SAFETY: Command queue is empty. Commands are posted after wakeup.
            unsafe {
                let target = collection_target(self.typer, gic.redistributors()[cpu].start);
                let address = (self.queue + offset) as *mut ItsCommand;
                address.write(ItsCommand::map_collection(cpu as u64, target));
            }
            offset += ItsCommand::BYTES;
        }
        if offset != 0 {
            clean_device_tables::<C>(&PhysRange::new(self.queue, self.queue + offset));
        }
    }
}

fn active_instances<C: LoaderConfig>() -> impl Iterator<Item = (usize, &'static ItsInstance)> {
    C::ITS
        .instances
        .iter()
        .enumerate()
        .filter(|(index, _)| C::ITS.devices.iter().any(|device| device.its == *index))
}

pub(crate) fn boot_its_count<C: LoaderConfig>() -> usize {
    active_instances::<C>().count()
}

/// # Safety
///
/// ITS has been initialized. During iteration, the loader holds a valid exclusive register mapping.
pub(crate) unsafe fn boot_its<C: LoaderConfig>() -> impl Iterator<Item = BootIts> {
    active_instances::<C>().map(|(index, instance)| {
        // SAFETY: The loader retains the ITS register mapping.
        let typer = unsafe { readq_relaxed(phys_to_device_virt(instance.base) + GITS_TYPER) };
        BootIts { base: instance.base, restore_bytes: restore_bytes::<C>(typer, index) }
    })
}

fn restore_bytes<C: LoaderConfig>(typer: u64, instance: usize) -> u64 {
    internal_targets::<C>(typer, instance).count() as u64 * ItsCommand::BYTES
}

fn internal_targets<C: LoaderConfig>(typer: u64, instance: usize) -> impl Iterator<Item = usize> {
    (0..C::CPU_MAP.len().min(its_hardware_collections(typer))).filter(move |&cpu| {
        C::ITS.devices.iter().any(|device| {
            device.its == instance
                && device.targets.iter().any(|&target| usize::from(target) == cpu)
        })
    })
}

unsafe fn collection_target(typer: u64, redist: PhysAddr) -> u64 {
    let target = if typer & (1 << 19) != 0 {
        redist.value()
    } else {
        // SAFETY: The caller guarantees a valid redistributor register window.
        let typer = unsafe { readq_relaxed(phys_to_device_virt(redist) + GICR_TYPER) };
        ((typer >> 8) & 0xffff) << 16
    };
    assert!(target < 1 << 52, "ITS target address exceeds supported width");
    target
}

fn wait<C: LoaderConfig>(name: &str, mut done: impl FnMut() -> bool) {
    let start = tick();
    while !done() {
        assert!(
            tick().wrapping_sub(start) < u64::from(C::COUNTER_FREQUENCY_HZ),
            "timed out waiting for {name}"
        );
        cpu_relax();
    }
}

/// Initialize physical LPI and ITS routing.
///
/// # Safety
///
/// Each core GIC must be ready. The caller must have exclusive access to ITS, and the device must
/// remain inactive. `space` must be a exclusive identity mapping of RAM. The returned range must be
/// hardware reserved.
pub(crate) unsafe fn init_its<C: LoaderConfig>(space: &PhysRange) -> PhysRange {
    let config = &C::ITS;
    if config.instances.is_empty() {
        return PhysRange::new(0, 0);
    }
    let IrqchipConfig::GicV3(gic) = &C::IRQCHIP else { unreachable!() };
    let end = lpi_range(config, C::CPU_MAP.len()).end;
    let mut ram = TableRam::new(space);
    // SAFETY: The primary core exclusively owns the redistributor's LPI configuration and all
    // dedicated table memory.
    unsafe {
        init_lpis::<C>(&mut ram, gic, end);
        for (index, instance) in active_instances::<C>() {
            let base = phys_to_device_virt(instance.base);
            let mut its = Its::init::<C>(base, &mut ram, index);
            its.map_devices::<C>(&mut ram, index);
            its.map_events::<C>(gic, index);
            its.prepare_restore::<C>(gic, index);
        }
    }
    println!("ITS: {} physical LPI routes", end - FIRST_LPI);
    ram.used()
}

unsafe fn init_lpis<C: LoaderConfig>(ram: &mut TableRam<'_>, gic: &GicV3Config, end: u32) {
    let bits = ceil_log2(end);
    let count = end - FIRST_LPI;
    let size = 1u64 << bits;
    // SAFETY: The redistributor is ready with LPIs disabled.
    unsafe {
        let distributor = phys_to_device_virt(gic.distributor());
        let typer = readl_relaxed(distributor + GICD_TYPER);
        assert!(
            typer & (1 << 17) != 0 && ((typer >> 19) & 31) + 1 >= bits,
            "GIC does not support configured LPI range"
        );
        let lpi_limit = (typer >> 11) & 31;
        assert!(
            lpi_limit == 0 || u64::from(count) <= 1u64 << (lpi_limit + 1),
            "LPI count exceeds GIC limit"
        );
        let bytes = size - u64::from(FIRST_LPI);
        let properties = ram.allocate(bytes, PAGE_SIZE, 1 << 52);
        // Bit 1 write-one: enables only the allocated LPI.
        ptr::write_bytes(properties as *mut u8, 0xa2, usize::try_from(bytes).unwrap());
        ptr::write_bytes(properties as *mut u8, 0xa3, count as usize);
        clean_device_tables::<C>(&PhysRange::new(properties, properties + bytes));
        for (cpu, redist) in gic.redistributors()[..C::CPU_MAP.len()].iter().enumerate() {
            if !lpi_range(&C::ITS, cpu).is_empty() {
                let bytes = align_up(size / 8, u64::SZ_64K);
                let pending = ram.allocate(bytes, u64::SZ_64K, 1 << 52);
                clean_device_tables::<C>(&PhysRange::new(pending, pending + bytes));
                let base = phys_to_device_virt(redist.start);
                configure_redist::<C>(base, properties | u64::from(bits - 1), pending);
            }
        }
    }
}

unsafe fn configure_redist<C: LoaderConfig>(base: usize, properties: u64, pending: u64) {
    // SAFETY: The primary core exclusively owns the redistributor's LPI configuration. Both tables
    // have been written back.
    unsafe {
        assert_ne!(readq_relaxed(base + GICR_TYPER) & 1, 0, "GICR has no physical LPIs");
        let control = readl_relaxed(base + GICR_CTLR);
        assert_eq!(control & GICR_ENABLE_LPIS, 0, "firmware has enabled LPIs");
        wait::<C>("GICR RWP", || readl_relaxed(base + GICR_CTLR) & GICR_CTLR_RWP == 0);
        program_base(base + GICR_PROPBASER, properties, GICR_ATTRIBUTES, 7);
        program_base(base + GICR_PENDBASER, pending, GICR_ATTRIBUTES, 7);
        system_complete();
        writel_relaxed(base + GICR_CTLR, control | GICR_ENABLE_LPIS);
        wait::<C>("GICR EnableLPIs", || {
            readl_relaxed(base + GICR_CTLR) & (GICR_ENABLE_LPIS | GICR_CTLR_RWP) == GICR_ENABLE_LPIS
        });
    }
}
