// SPDX-License-Identifier: Apache-2.0
//! 中断控制器接口及运行时操作的静态分发。

use moa_boot::{FIRST_LPI, FIRST_PPI, IrqchipConfig, MAX_GIC_IRQS};
use moa_time::Tick;
use moa_uapi::IpiNumber;

use super::common::wait_timeout;
use super::gicv2::GicV2;
use super::gicv3::{GicV3, SgiTarget};
use crate::config::KernelConfig;
use crate::object::{IrqState, IrqStatus};

/// 分发使用 INTID，EOIR 和 DIR 使用确认寄存器返回的原始令牌。
#[derive(Clone, Copy, Debug)]
pub(crate) struct IrqAck {
    pub(crate) intid: u32,
    pub(crate) token: u32,
}

pub(super) trait Irqchip {
    type Config;
    type IpiTarget: 'static;

    const MASKS_SGI_BY_PRIORITY: bool = false;

    /// 读取确认寄存器，取得当前最高优先级的待处理中断。
    unsafe fn acknowledge(config: &Self::Config) -> IrqAck;

    /// 写 EOIR 释放运行优先级。有 active 状态的中断保留该状态。
    unsafe fn handoff(config: &Self::Config, ack: IrqAck);

    /// 写 DIR 完全结束本次中断。调用方先完成设备侧写入。
    unsafe fn end(config: &Self::Config, token: u32);

    /// 读取待处理中断的 INTID，特殊编号表示没有可确认的中断。
    unsafe fn pending(config: &Self::Config) -> u32;

    /// 屏蔽指定中断并等待生效，保留 pending 状态。
    unsafe fn mask(config: &Self::Config, cpuid: usize, intid: u32, timeout: Tick);

    /// 启用指定中断，使已挂起的中断可以交付。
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
}

#[inline(always)]
pub(crate) unsafe fn irqchip_acknowledge<C: KernelConfig>() -> IrqAck {
    // SAFETY: IRQ 入口独占本核的确认寄存器。
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => GicV2::<C>::acknowledge(config),
            IrqchipConfig::GicV3(config) => GicV3::<C>::acknowledge(config),
        }
    }
}

#[inline(always)]
pub(crate) unsafe fn irqchip_handoff<C: KernelConfig>(ack: IrqAck) {
    // SAFETY: ack 来自本次 IRQ 入口的确认操作。
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => GicV2::<C>::handoff(config, ack),
            IrqchipConfig::GicV3(config) => GicV3::<C>::handoff(config, ack),
        }
    }
}

#[inline(always)]
pub(crate) unsafe fn irqchip_end<C: KernelConfig>(token: u32) {
    // SAFETY: 本核已对这个 IRQ 降低优先级，IRQ 仍处于 active 状态。
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => GicV2::<C>::end(config, token),
            IrqchipConfig::GicV3(config) => GicV3::<C>::end(config, token),
        }
    }
}

#[inline(always)]
pub(crate) unsafe fn irqchip_pending<C: KernelConfig>(lines: &[*mut IrqState]) -> bool {
    // SAFETY: 调用方保证传入本核的 IRQ 表，中断接口已初始化。
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => pending_with::<GicV2<C>>(config, lines),
            IrqchipConfig::GicV3(config) => pending_with::<GicV3<C>>(config, lines),
        }
    }
}

#[inline(always)]
pub(super) unsafe fn pending_with<I: Irqchip>(config: &I::Config, lines: &[*mut IrqState]) -> bool {
    // SAFETY: 本核中断接口已初始化，SGI 表项在查询期间由本核保活。
    unsafe {
        let intid = I::pending(config);
        // 使用与优先级屏蔽同步的 handler 状态过滤 SGI。
        if I::MASKS_SGI_BY_PRIORITY && (intid as usize) < FIRST_PPI {
            return lines[intid as usize]
                .as_ref()
                .is_some_and(|state| matches!(state.status, IrqStatus::Enabled));
        }
        !(MAX_GIC_IRQS..FIRST_LPI).contains(&intid)
    }
}

#[inline(always)]
pub(crate) unsafe fn irqchip_mask<C: KernelConfig>(cpuid: usize, intid: u32) {
    let timeout = const { wait_timeout::<C>() };
    // SAFETY: 调用方验证了 INTID 的归属，返回前确认屏蔽生效。
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => GicV2::<C>::mask(config, cpuid, intid, timeout),
            IrqchipConfig::GicV3(config) => GicV3::<C>::mask(config, cpuid, intid, timeout),
        }
    }
}

#[inline(always)]
pub(crate) unsafe fn irqchip_unmask<C: KernelConfig>(cpuid: usize, intid: u32) {
    // SAFETY: 调用方传入本核编号并已验证 INTID 的归属。
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => GicV2::<C>::unmask(config, cpuid, intid),
            IrqchipConfig::GicV3(config) => GicV3::<C>::unmask(config, cpuid, intid),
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
            GicV2::<C>::encode_ipi(number, selected.map(|cpu| &irqchip_data[cpu]), operands)
        },
        IrqchipConfig::GicV3(_) => {
            GicV3::<C>::encode_ipi(number, selected.map(|cpu| &sgi_targets[cpu]), operands)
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
            IrqchipConfig::GicV2(config) => GicV2::<C>::send_ipi(config, operands, local_only),
            IrqchipConfig::GicV3(config) => GicV3::<C>::send_ipi(config, operands, local_only),
        }
    }
}
