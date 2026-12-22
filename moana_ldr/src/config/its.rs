//! 板级 ITS 拓扑和静态消息中断路由。

use moa_boot::{BootIts, FIRST_LPI, IrqchipConfig, LPI_INTID_LIMIT, const_mmio_table};
use moa_sizes::Sizes;
use moa_uapi::{PhysAddr, PhysRange};

use super::LoaderConfig;
use super::memory::overlaps_any;
use crate::drivers;

/// ITS 寄存器窗口。
#[derive(Debug)]
pub struct ItsInstance {
    /// 物理基址，按 64 KiB 对齐。窗口大小为 128 KiB。
    pub base: PhysAddr,
}

impl ItsInstance {
    pub(crate) const fn mmio(&self) -> PhysRange {
        PhysRange::from(self.base, BootIts::MMIO_BYTES)
    }
}

/// 设备的静态 MSI 路由。
#[derive(Debug)]
pub struct ItsDevice {
    /// `instances` 中的 ITS 下标。
    pub its: usize,
    /// ITS 识别的硬件 `DeviceID`。
    pub device_id: u32,
    /// 起始 EventID，后续向量依次递增。
    /// 多向量 MSI 须遵守设备的消息数据和向量数对齐要求。
    pub first_event: u32,
    /// 按向量排列的逻辑目标核号。
    pub targets: &'static [u16],
}

/// 板级 ITS 拓扑和路由。
///
/// 固件须允许访问 ITS 寄存器，设备和 LPI 在初始化前须保持静止。
#[derive(Debug)]
pub struct ItsConfig {
    /// 共用物理 LPI 编号空间的 ITS 实例。
    pub instances: &'static [ItsInstance],
    /// 设备路由表。每核按设备及向量顺序分配 LPI。
    pub devices: &'static [ItsDevice],
}

impl ItsConfig {
    /// 板型未配置 ITS。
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
