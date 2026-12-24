//! Board-level ITS topology and static message interrupt routing.

use moa_boot::{BootIts, FIRST_LPI, IrqchipConfig, LPI_INTID_LIMIT, const_mmio_table};
use moa_sizes::Sizes;
use moa_uapi::{PhysAddr, PhysRange};

use super::LoaderConfig;
use super::memory::overlaps_any;
use crate::drivers;

/// ITS register window.
#[derive(Debug)]
pub struct ItsInstance {
    /// Physical base address, 64 KiB aligned. Window size is 128 KiB.
    pub base: PhysAddr,
}

impl ItsInstance {
    pub(crate) const fn mmio(&self) -> PhysRange {
        PhysRange::from(self.base, BootIts::MMIO_BYTES)
    }
}

/// Static MSI routing for the device.
#[derive(Debug)]
pub struct ItsDevice {
    /// Index of ITS in `instances`.
    pub its: usize,
    /// Hardware `DeviceID` identified by ITS.
    pub device_id: u32,
    /// Starting `EventID`. Subsequent vectors increment sequentially. MSI with multiple vectors
    /// must adhere to the device's message data and vector count alignment requirements.
    pub first_event: u32,
    /// Logical target core number arranged in vector form.
    pub targets: &'static [u16],
}

/// Board-level ITS topology and routing.
///
/// Firmware must allow access to ITS registers, and devices and LPIs must remain
/// inactive prior to initialization.
#[derive(Debug)]
pub struct ItsConfig {
    /// ITS instance sharing a physical LPI number space.
    pub instances: &'static [ItsInstance],
    /// Device routing table. Per-core allocates LPIs in device and vector order.
    pub devices: &'static [ItsDevice],
}

impl ItsConfig {
    /// ITS not configured for board type.
    pub const NONE: Self = Self { instances: &[], devices: &[] };
}

pub(crate) const fn its_mmio<C: LoaderConfig>() -> &'static [PhysRange] {
    const {
        let mut ranges = &[] as &[PhysRange];
        let mut instances = C::ITS.instances;
        while let Some((instance, rest)) = instances.split_first() {
            ranges = const_mmio_table(&[ranges, &[instance.mmio()]]);
            instances = rest;
        }
        ranges
    }
}

pub(super) const fn validate<C: LoaderConfig>() {
    let its = &C::ITS;
    if its.instances.is_empty() {
        assert!(its.devices.is_empty(), "ITS devices require an ITS instance");
        return;
    }
    assert!(matches!(C::IRQCHIP, IrqchipConfig::GicV3(_)), "ITS requires GICv3");
    assert!(!C::BOOT_RESOURCES.ram.is_empty(), "ITS requires BOOT_RESOURCES RAM");
    assert!(!its.devices.is_empty(), "ITS devices are missing");
    let mut mmio = its_mmio::<C>();
    while let Some((range, rest)) = mmio.split_first() {
        assert!(moa_align::is_aligned(range.start.value(), u64::SZ_64K), "misaligned ITS MMIO");
        assert!(!overlaps_any(range, rest), "overlapping ITS instances");
        assert!(
            !overlaps_any(range, drivers::gic_and_serial_ranges::<C>()),
            "ITS MMIO overlaps another controller"
        );
        mmio = rest;
    }
    let mut cpus = C::CPU_MAP;
    while let Some((cpu, rest)) = cpus.split_first() {
        let mut mmio = its_mmio::<C>();
        while let Some((range, rest)) = mmio.split_first() {
            assert!(!overlaps_any(range, cpu.devices()), "ITS MMIO assigned to a CPU");
            mmio = rest;
        }
        cpus = rest;
    }
    validate_devices::<C>();
}

const fn validate_devices<C: LoaderConfig>() {
    let its = &C::ITS;
    let mut total = 0;
    let mut devices = its.devices;
    while let Some((device, rest)) = devices.split_first() {
        assert!(device.its < its.instances.len(), "invalid ITS instance");
        let count = device.targets.len();
        assert!(count != 0 && count <= 2048, "invalid MSI vector count");
        assert!(device.first_event as u64 + count as u64 <= 1 << 32, "EventID overflow");
        total += count;
        assert!(total <= (LPI_INTID_LIMIT - FIRST_LPI) as usize, "LPI space exhausted");
        let mut targets = device.targets;
        while let Some((&target, rest)) = targets.split_first() {
            assert!((target as usize) < C::CPU_MAP.len(), "invalid MSI target CPU");
            targets = rest;
        }
        let mut others = rest;
        while let Some((other, rest)) = others.split_first() {
            assert!(
                device.its != other.its || device.device_id != other.device_id,
                "duplicate DeviceID within ITS"
            );
            others = rest;
        }
        devices = rest;
    }
}
