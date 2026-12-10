// SPDX-License-Identifier: Apache-2.0
//! 按内核编译期配置选择中断控制器。

use moa_boot::{BootCpu, GicV2Config, GicV3Config, IrqchipConfig, MmioRanges};
use moa_time::Tick;
use moa_uapi::{IpiNumber, PhysRange};

use super::common::{MaskWait, wait_timeout};
use super::gicv2::GicV2;
use super::gicv3::{GicV3, SgiTarget};
use super::power::{SpiBank, spi_snapshot, suspend_with};
use crate::config::{KernelConfig, SuspendState};
use crate::kernel::KernelState;
use crate::syscall::Result;

/// 分发使用 INTID，EOI 使用确认寄存器返回的原始令牌。
#[derive(Clone, Copy)]
pub(crate) struct IrqAck {
    pub(crate) intid: u32,
    pub(super) token: u32,
}

pub(super) trait Irqchip {
    type Config;
    type IpiTarget: 'static;
    type LocalSnapshot;
    type SpiRoutes;

    const DISTRIBUTOR_RWP: u32;
    const DISTRIBUTOR_GROUPS: u32;

    fn distributor(config: &Self::Config) -> usize;

    /// 读取确认寄存器，取得当前最高优先级的待处理中断。
    unsafe fn acknowledge(config: &Self::Config) -> IrqAck;

    /// 结束本次中断处理，使用确认操作保留的原始令牌。
    unsafe fn end(config: &Self::Config, ack: IrqAck);

    /// 查询是否有待处理的中断。
    unsafe fn pending(config: &Self::Config) -> bool;

    unsafe fn mask(config: &Self::Config, cpuid: usize, intid: u32) -> Option<MaskWait>;

    unsafe fn unmask(config: &Self::Config, cpuid: usize, intid: u32);

    /// 按控制器格式编码目标，返回写入的操作数数量。
    /// `operands` 须已清零，并能容纳该拓扑的所有目标组。
    fn encode_ipi<'a>(
        number: IpiNumber,
        targets: impl Iterator<Item = &'a Self::IpiTarget>,
        operands: &mut [u64],
    ) -> usize;

    /// 发送按本控制器编码的操作数。
    unsafe fn send_ipi(config: &Self::Config, operands: &[u64], local_only: bool);

    unsafe fn save_local(config: &Self::Config, cpuid: usize) -> Self::LocalSnapshot;

    unsafe fn quiesce_local(
        config: &Self::Config,
        cpuid: usize,
        saved: &Self::LocalSnapshot,
        timeout: Tick,
    ) -> bool;

    unsafe fn restore_local(
        config: &Self::Config,
        cpuid: usize,
        saved: &Self::LocalSnapshot,
        timeout: Tick,
    );

    unsafe fn save_distributor_config(
        config: &Self::Config,
        irq_count: usize,
        banks: &mut [SpiBank<Self::SpiRoutes>],
    );

    unsafe fn restore_distributor(
        config: &Self::Config,
        irq_count: usize,
        banks: &[SpiBank<Self::SpiRoutes>],
        control: u32,
        timeout: Tick,
    );
}

pub(crate) const fn irqchip_mmio_ranges<C: KernelConfig>() -> &'static [PhysRange] {
    const {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => GicV2Config::mmio_ranges(config),
            IrqchipConfig::GicV3(config) => GicV3Config::mmio_ranges(config),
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
pub(crate) unsafe fn irqchip_end<C: KernelConfig>(ack: IrqAck, masked: Option<&MaskWait>) {
    // SAFETY: ack 来自本次 IRQ 入口的确认操作。
    unsafe {
        if let Some(masked) = masked {
            masked.complete(const { wait_timeout::<C>() });
        }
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
pub(crate) unsafe fn irqchip_mask<C: KernelConfig>(cpuid: usize, intid: u32) -> Option<MaskWait> {
    // SAFETY: 调用方传入本核编号并已验证 INTID 的归属。
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => GicV2::mask(config, cpuid, intid),
            IrqchipConfig::GicV3(config) => GicV3::mask(config, cpuid, intid),
        }
    }
}

#[inline(always)]
pub(crate) unsafe fn irqchip_mask_sync<C: KernelConfig>(cpuid: usize, intid: u32) {
    // SAFETY: 调用方保证 INTID 属于本核，返回前须确认屏蔽生效。
    unsafe {
        if let Some(masked) = irqchip_mask::<C>(cpuid, intid) {
            masked.complete(const { wait_timeout::<C>() });
        }
    }
    moa_barrier::system_complete();
}

#[inline(always)]
pub(crate) unsafe fn irqchip_unmask<C: KernelConfig>(cpuid: usize, intid: u32) {
    // SAFETY: 调用方传入本核编号并已验证 INTID 的归属。
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => GicV2::unmask(config, cpuid, intid),
            IrqchipConfig::GicV3(config) => GicV3::unmask(config, cpuid, intid),
        }
    }
}

pub(crate) fn irqchip_encode_ipi<C: KernelConfig>(
    number: IpiNumber,
    selected: impl Iterator<Item = usize>,
    irqchip_data: &[u8],
    sgi_targets: &[SgiTarget],
    operands: &mut [u64],
) -> usize {
    match &C::IRQCHIP {
        IrqchipConfig::GicV2(_) => {
            GicV2::encode_ipi(number, selected.map(|cpu| &irqchip_data[cpu]), operands)
        },
        IrqchipConfig::GicV3(_) => {
            GicV3::encode_ipi(number, selected.map(|cpu| &sgi_targets[cpu]), operands)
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

/// 在加载器完成中断路由后，记录运行期间固定的 SPI 配置。
#[moa_sec_macros::init]
pub(crate) unsafe fn irqchip_init_spi_snapshot<C: KernelConfig>(
    irq_count: usize,
    storage: &mut [u8],
) {
    // SAFETY: 存储按控制器布局分配，MMIO 窗口已安装。
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => {
                GicV2::save_distributor_config(config, irq_count, spi_snapshot::<GicV2>(storage));
            },
            IrqchipConfig::GicV3(config) => {
                GicV3::save_distributor_config(config, irq_count, spi_snapshot::<GicV3>(storage));
            },
        }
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
                suspend_with::<GicV2, C>(config, kernel, state, offline, alarm, enter)
            },
            IrqchipConfig::GicV3(config) => {
                suspend_with::<GicV3, C>(config, kernel, state, offline, alarm, enter)
            },
        }
    }
}

#[moa_sec_macros::init]
pub(crate) fn irqchip_init_ipi<C: KernelConfig>(
    cpus: &[BootCpu],
    irqchip_data: &[u8],
    sgi_targets: &mut [SgiTarget],
) -> usize {
    match &C::IRQCHIP {
        IrqchipConfig::GicV2(_) => {
            assert!(cpus.len() <= GicV2Config::MAX_CPUS);
            assert_eq!(irqchip_data.len(), cpus.len());
            1
        },
        IrqchipConfig::GicV3(_) => {
            assert!(irqchip_data.is_empty());
            GicV3::init_ipi(cpus, sgi_targets)
        },
    }
}
