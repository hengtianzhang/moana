// SPDX-License-Identifier: Apache-2.0
use moa_boot::{BootConfig, GicV2Config, PsciConduit};
use moa_cpucap::CpuCap;
use moa_uapi::PhysAddr;

use crate::config::{IrqchipConfig, KernelConfig};

pub(super) struct TestBoard<const HZ: u32 = 1_000_000_000>;

impl<const HZ: u32> BootConfig for TestBoard<HZ> {
    const PHYS_BASE: PhysAddr = PhysAddr::from(0);
    const PA_BITS: u8 = 48;
    const VA_BITS: u8 = 48;
    const COUNTER_FREQUENCY_HZ: u32 = HZ;
    const PSCI_CONDUIT: PsciConduit = PsciConduit::Hvc;
    const DMA_CACHE_ALIGNMENT: usize = 0;
    const ASID_BITS: u8 = 8;
    const ICACHE_LINE_BYTES: u32 = 64;
    const DCACHE_LINE_BYTES: u32 = 64;
    const ICACHE_PIPT: bool = false;
    const ICACHE_MAINTENANCE_STEP_BYTES: u32 = 64;
    const DCACHE_MAINTENANCE_STEP_BYTES: u32 = 64;
    const CPU_CAP: CpuCap = CpuCap::NONE;
    const IRQCHIP: IrqchipConfig =
        IrqchipConfig::GicV2(GicV2Config::new(PhysAddr::from(0), PhysAddr::from(0)));
}

impl<const HZ: u32> KernelConfig for TestBoard<HZ> {
    const TIMER_INTID: u16 = 27;
    const PMU_INTID: u16 = 23;
}
