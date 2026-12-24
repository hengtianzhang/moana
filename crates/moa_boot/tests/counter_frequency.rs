//! Verify the counter frequency of the boot configuration via public interfaces.

use moa_boot::{BootConfig, GicV2Config, IrqchipConfig, PsciConduit, validate_boot_config};
use moa_cpucap::CpuCap;
use moa_sizes::Sizes;
use moa_uapi::PhysAddr;

struct Board<const HZ: u32>;

impl<const HZ: u32> BootConfig for Board<HZ> {
    const PHYS_BASE: PhysAddr = PhysAddr::from(0);
    const PA_BITS: u8 = 48;
    const VA_BITS: u8 = 48;
    const COUNTER_FREQUENCY_HZ: u32 = HZ;
    const PSCI_CONDUIT: PsciConduit = PsciConduit::Hvc;
    const DMA_CACHE_ALIGNMENT: usize = 0;
    const ASID_BITS: u8 = 8;
    const ICACHE_LINE_BYTES: u32 = u32::SZ_64;
    const DCACHE_LINE_BYTES: u32 = u32::SZ_64;
    const ICACHE_PIPT: bool = false;
    const ICACHE_MAINTENANCE_STEP_BYTES: u32 = u32::SZ_64;
    const DCACHE_MAINTENANCE_STEP_BYTES: u32 = u32::SZ_64;
    const CPU_CAP: CpuCap = CpuCap::NONE;
    const IRQCHIP: IrqchipConfig =
        IrqchipConfig::GicV2(GicV2Config::new(PhysAddr::from(0), PhysAddr::from(0)));
}

#[test]
fn accepts_maximum_frequency() {
    validate_boot_config::<Board<{ u32::MAX }>>();
}

#[test]
#[should_panic(expected = "COUNTER_FREQUENCY_HZ must be nonzero")]
fn rejects_zero_frequency() {
    validate_boot_config::<Board<0>>();
}
