// SPDX-License-Identifier: Apache-2.0
//! 为本核运行期状态分配常驻存储，复制后备启动表。

use core::slice;

use moa_boot::{BootCpu, BootInfo, FIRST_SPI, IrqchipConfig, MAX_GIC_IRQS};

use super::boot;
use super::memblock::{Memblock, allocate, copy_boot_table};
use crate::arch::{self, SgiTarget};
use crate::config::KernelConfig;
use crate::kernel::{DomainEntry, KernelState, ReadyDomain, ReadyQueues};
use crate::object::IrqState;

/// # Safety
/// 线性映射须已安装，BootInfo 和 SPI 尾表须保持有效。
#[moa_sec_macros::init]
pub(super) unsafe fn init_runtime<C: KernelConfig>(
    k: &mut KernelState,
    memblock: &mut Memblock,
    boot: &BootInfo,
    spis: &[u16],
) {
    // SAFETY: 调用方保活启动信息，本核独占分配器及其返回的存储。
    unsafe {
        k.topology.cpus = copy_boot_table(memblock, boot::boot_table::<BootCpu>(boot, boot.cpus));

        let domains = boot.domain_count as usize;
        let ready = allocate::<ReadyDomain>(
            memblock,
            (domains * size_of::<ReadyDomain>()) as u64,
            align_of::<ReadyDomain>() as u64,
        );
        k.sched.ready = ReadyQueues::from_storage(ready, domains);
        let entries = allocate::<DomainEntry>(
            memblock,
            (domains * size_of::<DomainEntry>()) as u64,
            align_of::<DomainEntry>() as u64,
        );
        k.sched.domains.init_entries(slice::from_raw_parts_mut(entries, domains));

        let irq_count = boot.irq_count as usize;
        assert!(
            (FIRST_SPI..MAX_GIC_IRQS as usize).contains(&irq_count) && irq_count.is_multiple_of(32)
                || irq_count == MAX_GIC_IRQS as usize,
            "invalid GIC INTID count"
        );
        let lines = allocate::<*mut IrqState>(
            memblock,
            (irq_count * size_of::<*mut IrqState>()) as u64,
            align_of::<*mut IrqState>() as u64,
        );
        k.irq.lines = slice::from_raw_parts_mut(lines, irq_count);
        let banks = irq_count.div_ceil(32);
        let routes =
            allocate::<u32>(memblock, (banks * size_of::<u32>()) as u64, align_of::<u32>() as u64);
        let routes = slice::from_raw_parts_mut(routes, banks);
        for &irq in spis {
            let irq = usize::from(irq);
            assert!((FIRST_SPI..irq_count).contains(&irq));
            routes[irq / 32] |= 1 << (irq % 32);
        }
        k.irq.routed_spis = routes;

        let irqchip_data = boot::boot_table::<u8>(boot, boot.irqchip_data);
        let cpus = k.topology.cpus;
        let targets = if matches!(C::IRQCHIP, IrqchipConfig::GicV3(_)) {
            let storage = allocate::<SgiTarget>(
                memblock,
                (cpus.len() * size_of::<SgiTarget>()) as u64,
                align_of::<SgiTarget>() as u64,
            );
            slice::from_raw_parts_mut(storage, cpus.len())
        } else {
            &mut []
        };
        k.irq.sgi_groups = arch::irqchip_init_ipi::<C>(cpus, irqchip_data, targets);
        k.irq.irqchip_data = copy_boot_table(memblock, irqchip_data);
        k.irq.sgi_targets = targets;
        if C::SUSPEND.deep.as_ref().is_some_and(|state| state.save_distributor) {
            let (bytes, align) = arch::irqchip_spi_snapshot_layout::<C>(irq_count);
            if bytes != 0 {
                let storage = allocate::<u8>(memblock, bytes as u64, align as u64);
                k.power.spi_save = slice::from_raw_parts_mut(storage, bytes);
                arch::irqchip_init_spi_snapshot::<C>(irq_count, k.power.spi_save);
            }
        }
    }
}
