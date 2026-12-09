// SPDX-License-Identifier: Apache-2.0
//! 按内核编译期配置选择中断控制器。

use moa_boot::{BootCpu, IrqchipConfig, MmioRanges};
use moa_time::Tick;
use moa_uapi::{IpiNumber, PhysRange};

use super::gicv2::GicV2;
use super::gicv3::GicV3;
use super::power::{SpiBank, suspend_with};
use crate::config::{KernelConfig, SuspendState};
use crate::kernel::KernelState;
use crate::syscall::Result;

/// 分发使用 INTID，EOI 使用确认寄存器返回的原始令牌。
#[derive(Clone, Copy)]
pub(crate) struct IrqAck {
    pub(crate) intid: u32,
    pub(super) token: u32,
}

pub(super) trait Irqchip: const MmioRanges<Self::Config> {
    type Config;
    type IpiTarget;
    type LocalSnapshot;
    type SpiRoutes;

    const DISTRIBUTOR_RWP: u32;

    fn distributor(config: &Self::Config) -> usize;

    /// 读取确认寄存器，取得当前最高优先级的待处理中断。
    unsafe fn acknowledge(config: &Self::Config) -> IrqAck;

    /// 结束本次中断处理，使用确认操作保留的原始令牌。
    unsafe fn end(config: &Self::Config, ack: IrqAck);

    /// 查询是否有待处理的中断。
    unsafe fn pending(config: &Self::Config) -> bool;

    unsafe fn set_masked(config: &Self::Config, cpuid: usize, intid: u32, masked: bool);

    /// 返回此拓扑需要预留的 IPI 操作数容量。
    fn ipi_group_count(cpus: &[BootCpu]) -> usize;

    /// 按控制器格式编码目标，返回写入的操作数数量。
    /// `operands` 须能容纳该拓扑的所有目标组。
    fn encode_ipi(
        number: IpiNumber,
        targets: impl Iterator<Item = Self::IpiTarget>,
        operands: &mut [u64],
    ) -> usize;

    /// 发送按本控制器编码的操作数。
    unsafe fn send_ipi(config: &Self::Config, operands: &[u64], local_only: bool);

    unsafe fn save_local(config: &Self::Config, cpuid: usize) -> Self::LocalSnapshot;

    unsafe fn quiesce_local(
        config: &Self::Config,
        cpuid: usize,
        saved: &Self::LocalSnapshot,
    ) -> bool;

    unsafe fn restore_local(config: &Self::Config, cpuid: usize, saved: &Self::LocalSnapshot);

    unsafe fn save_distributor(
        config: &Self::Config,
        irq_count: usize,
        banks: &mut [SpiBank<Self::SpiRoutes>],
    ) -> u32;

    unsafe fn restore_distributor(
        config: &Self::Config,
        irq_count: usize,
        banks: &[SpiBank<Self::SpiRoutes>],
        control: u32,
    );
}

pub(crate) const fn irqchip_mmio_ranges<C: KernelConfig>() -> &'static [PhysRange] {
    const {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => GicV2::mmio_ranges(config),
            IrqchipConfig::GicV3(config) => GicV3::mmio_ranges(config),
        }
    }
}

#[inline(always)]
pub(crate) unsafe fn irqchip_acknowledge<C: KernelConfig>() -> IrqAck {
    // SAFETY: IRQ 入口独占本核的确认寄存器。
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => GicV2::acknowledge(config),
            IrqchipConfig::GicV3(config) => GicV3::acknowledge(config),
        }
    }
}

#[inline(always)]
pub(crate) unsafe fn irqchip_end<C: KernelConfig>(ack: IrqAck) {
    // SAFETY: ack 来自本次 IRQ 入口的确认操作。
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => GicV2::end(config, ack),
            IrqchipConfig::GicV3(config) => GicV3::end(config, ack),
        }
    }
}

#[inline(always)]
pub(crate) fn irqchip_pending<C: KernelConfig>() -> bool {
    // SAFETY: 启动已启用本核的中断接口，读取只观察待处理状态。
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => GicV2::pending(config),
            IrqchipConfig::GicV3(config) => GicV3::pending(config),
        }
    }
}

#[inline(always)]
pub(crate) unsafe fn irqchip_set_masked<C: KernelConfig>(cpuid: usize, intid: u32, masked: bool) {
    // SAFETY: 调用方传入本核编号并已验证 INTID 的归属。
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => GicV2::set_masked(config, cpuid, intid, masked),
            IrqchipConfig::GicV3(config) => GicV3::set_masked(config, cpuid, intid, masked),
        }
    }
}

#[inline(always)]
fn irqchip_ipi_group_count<C: KernelConfig>(cpus: &[BootCpu]) -> usize {
    match &C::IRQCHIP {
        IrqchipConfig::GicV2(_) => GicV2::ipi_group_count(cpus),
        IrqchipConfig::GicV3(_) => GicV3::ipi_group_count(cpus),
    }
}

pub(crate) fn irqchip_encode_ipi<C: KernelConfig>(
    number: IpiNumber,
    selected: impl Iterator<Item = usize>,
    cpus: &[BootCpu],
    sgi_targets: &[u8],
    operands: &mut [u64],
) -> usize {
    match &C::IRQCHIP {
        IrqchipConfig::GicV2(_) => {
            GicV2::encode_ipi(number, selected.map(|cpu| sgi_targets[cpu]), operands)
        },
        IrqchipConfig::GicV3(_) => {
            GicV3::encode_ipi(number, selected.map(|cpu| cpus[cpu].affinity), operands)
        },
    }
}

/// # Safety
/// 操作数切片须非空，并按 `C` 的控制器编码。GICv2 只接受一个操作数。
/// 仅当目标只包含本核时，`local_only` 才能为真。
#[inline(always)]
pub(crate) unsafe fn irqchip_send_ipi<C: KernelConfig>(operands: &[u64], local_only: bool) {
    // SAFETY: 调用方持有按本控制器编码并校验过的 SGI 操作数。
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => GicV2::send_ipi(config, operands, local_only),
            IrqchipConfig::GicV3(config) => GicV3::send_ipi(config, operands, local_only),
        }
    }
}

pub(crate) const fn irqchip_spi_snapshot_layout<C: KernelConfig>(
    irq_count: usize,
) -> (usize, usize) {
    match &C::IRQCHIP {
        IrqchipConfig::GicV2(_) => SpiBank::<<GicV2 as Irqchip>::SpiRoutes>::layout(irq_count),
        IrqchipConfig::GicV3(_) => SpiBank::<<GicV3 as Irqchip>::SpiRoutes>::layout(irq_count),
    }
}

pub(crate) unsafe fn irqchip_suspend<C: KernelConfig>(
    kernel: &mut KernelState,
    state: &SuspendState,
    offline: bool,
    alarm: Option<&Tick>,
    enter: impl FnOnce(&mut KernelState) -> Result<i32>,
) -> Result<i32> {
    // SAFETY: 调用方在屏蔽 IRQ 的情况下独占内核和本地接口。
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => {
                suspend_with::<GicV2>(config, kernel, state, offline, alarm, enter)
            },
            IrqchipConfig::GicV3(config) => {
                suspend_with::<GicV3>(config, kernel, state, offline, alarm, enter)
            },
        }
    }
}

#[moa_sec_macros::init]
pub(crate) fn irqchip_init_ipi<C: KernelConfig>(
    cpus: &[BootCpu],
    boot_data: &[u8],
    sgi_targets: &mut [u8],
) -> usize {
    match &C::IRQCHIP {
        IrqchipConfig::GicV2(_) => sgi_targets[..cpus.len()].copy_from_slice(boot_data),
        IrqchipConfig::GicV3(_) => assert!(boot_data.is_empty()),
    }
    irqchip_ipi_group_count::<C>(cpus)
}
