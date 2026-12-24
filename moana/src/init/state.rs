// SPDX-License-Identifier: Apache-2.0
//! Allocate permanent storage for this core's runtime state and copy the backing boot tables.

use core::slice;

use moa_boot::{BootInfo, IrqchipConfig, PAGE_SIZE, Result};

use super::memblock::{Memblock, allocate, copy_boot_table};
use super::paging;
use crate::arch::{self, ItsState, SgiTarget};
use crate::config::KernelConfig;
use crate::kernel::{DomainEntry, KERNEL, ReadyDomain, ReadyQueues};
use crate::object::{AsidTable, IrqState};

/// # Safety
///
/// The linear mapping must be installed, and the startup block and trailing table must remain
/// valid. This core has exclusive access to kernel state and bootstraps the allocator.
#[moa_sec_macros::init]
pub(super) unsafe fn init_runtime<C: KernelConfig>(
    memblock: &mut Memblock,
    boot: &BootInfo,
) -> Result<()> {
    // SAFETY: The caller keeps the boot information alive. This core exclusively owns the allocator
    // and the storage it returns.
    unsafe {
        let mut k = KERNEL.fake_lock();
        k.cpuid = boot.cpuid;
        k.context.debug.slot_counts = arch::read_debug_slots();
        k.context.debug.reset();
        if C::CPU_CAP.has_pmuv3 {
            k.context.pmu.init();
        }
        k.topology.cpus = copy_boot_table::<C, _>(memblock, boot.cpus())?;

        let domains = boot.domain_count as usize;
        let ready = allocate::<C, ReadyDomain>(
            memblock,
            (domains * size_of::<ReadyDomain>()) as u64,
            align_of::<ReadyDomain>() as u64,
        )?;
        k.sched.ready = ReadyQueues::from_storage(ready, domains);
        let entries = allocate::<C, DomainEntry>(
            memblock,
            (domains * size_of::<DomainEntry>()) as u64,
            align_of::<DomainEntry>() as u64,
        )?;
        k.sched.domains.init_entries(slice::from_raw_parts_mut(entries, domains));

        let (bytes, align) = const { AsidTable::storage_layout::<C>() };
        let asids = allocate::<C, u8>(memblock, bytes, align)?;
        k.vm.asids = AsidTable::from_storage::<C>(asids);
        let empty = allocate::<C, u8>(memblock, PAGE_SIZE, PAGE_SIZE)?;
        k.vm.empty_mmu = arch::mmu_value(arch::virt_to_phys::<C>(empty as u64), 0);

        let irq_count = boot.irq_count as usize;
        let lines = allocate::<C, *mut IrqState>(
            memblock,
            (irq_count * size_of::<*mut IrqState>()) as u64,
            align_of::<*mut IrqState>() as u64,
        )?;
        k.irq.lines = slice::from_raw_parts_mut(lines, irq_count);
        if boot.lpi_intids.count != 0 {
            let count = boot.lpi_intids.count as usize;
            let lpis = allocate::<C, *mut IrqState>(
                memblock,
                (count * size_of::<*mut IrqState>()) as u64,
                align_of::<*mut IrqState>() as u64,
            )?;
            k.irq.lpi_base = boot.lpi_intids.base;
            k.irq.lpis = slice::from_raw_parts_mut(lpis, count);
        }
        let banks = irq_count.div_ceil(32);
        let routes = allocate::<C, u32>(
            memblock,
            (banks * size_of::<u32>()) as u64,
            align_of::<u32>() as u64,
        )?;
        let routes = slice::from_raw_parts_mut(routes, banks);
        for &irq in boot.spi_intids() {
            let irq = usize::from(irq);
            routes[irq / 32] |= 1 << (irq % 32);
        }
        k.irq.routed_spis = routes;

        let cpus = k.topology.cpus;
        let targets = if matches!(C::IRQCHIP, IrqchipConfig::GicV3(_)) {
            let storage = allocate::<C, SgiTarget>(
                memblock,
                (cpus.len() * size_of::<SgiTarget>()) as u64,
                align_of::<SgiTarget>() as u64,
            )?;
            slice::from_raw_parts_mut(storage, cpus.len())
        } else {
            &mut []
        };
        k.irq.sgi_groups = arch::irqchip_init_ipi::<C>(cpus, targets);
        k.irq.sgi_targets = targets;
        if matches!(C::IRQCHIP, IrqchipConfig::GicV2(_)) {
            k.irq.irqchip_data = copy_boot_table::<C, _>(memblock, boot.irqchip_data())?;
        } else if C::SUSPEND.deep.is_some() {
            let instances = boot.its();
            if !instances.is_empty() {
                let storage = allocate::<C, ItsState>(
                    memblock,
                    (instances.len() * size_of::<ItsState>()) as u64,
                    align_of::<ItsState>() as u64,
                )?;
                for (index, instance) in instances.iter().enumerate() {
                    storage.add(index).write(ItsState::new(instance));
                }
                k.power.its = slice::from_raw_parts_mut(storage, instances.len());
            }
        }
        if C::SUSPEND.deep.as_ref().is_some_and(|state| state.save_distributor) {
            let (bytes, align) = arch::irqchip_spi_snapshot_layout::<C>(irq_count);
            if bytes != 0 {
                let storage = allocate::<C, u8>(memblock, bytes as u64, align as u64)?;
                k.power.spi_save = slice::from_raw_parts_mut(storage, bytes);
                arch::irqchip_init_spi_snapshot::<C>(irq_count, k.power.spi_save);
            }
        }
    }
    // SAFETY: The kernel page table is installed, and the previous
    // kernel-state borrowing has ended.
    unsafe { paging::init_resume_idmap::<C>(memblock, boot) }
}
