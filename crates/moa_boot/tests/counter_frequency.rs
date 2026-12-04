//! 通过公开接口校验启动配置的计数器频率。

use moa_boot::{BootConfig, PsciConduit};
use moa_cpucap::CpuCap;
use moa_sizes::Sizes;

struct Board<const HZ: u64>;

impl<const HZ: u64> BootConfig for Board<HZ> {
    const PA_BITS: u8 = 48;
    const VA_BITS: u8 = 48;
    const COUNTER_FREQUENCY_HZ: u64 = HZ;
    const PSCI_CONDUIT: PsciConduit = PsciConduit::Hvc;
    const DMA_CACHE_ALIGNMENT: usize = 0;
    const ASID_BITS: u8 = 8;
    const ICACHE_LINE_BYTES: u32 = u32::SZ_64;
    const DCACHE_LINE_BYTES: u32 = u32::SZ_64;
    const ICACHE_PIPT: bool = false;
    const ICACHE_MAINTENANCE_STEP_BYTES: u32 = u32::SZ_64;
    const DCACHE_MAINTENANCE_STEP_BYTES: u32 = u32::SZ_64;
    const CPU_CAP: CpuCap = CpuCap::NONE;
}

#[test]
fn accepts_maximum_frequency() {
    moa_boot::validate_boot_config::<Board<{ u32::MAX as u64 }>>(false);
}

#[test]
#[should_panic(expected = "COUNTER_FREQUENCY_HZ must fit the nonzero 32-bit CNTFRQ_EL0 frequency")]
fn rejects_zero_frequency() {
    moa_boot::validate_boot_config::<Board<0>>(false);
}

#[test]
#[should_panic(expected = "COUNTER_FREQUENCY_HZ must fit the nonzero 32-bit CNTFRQ_EL0 frequency")]
fn rejects_frequency_just_above_u32_range() {
    moa_boot::validate_boot_config::<Board<{ u32::MAX as u64 + 1 }>>(false);
}

#[test]
#[should_panic(expected = "COUNTER_FREQUENCY_HZ must fit the nonzero 32-bit CNTFRQ_EL0 frequency")]
fn rejects_out_of_range_frequency_with_nonzero_low_bits() {
    moa_boot::validate_boot_config::<Board<{ u32::MAX as u64 + 2 }>>(false);
}
