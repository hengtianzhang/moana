// SPDX-License-Identifier: Apache-2.0
//! 按内核编译期配置选择中断控制器。

use moa_boot::{GicV2Config, GicV3Config, IrqchipConfig, MmioRanges};
use moa_uapi::PhysRange;

use crate::config::KernelConfig;

pub(crate) const fn mmio_ranges<C: KernelConfig>() -> &'static [PhysRange] {
    const {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => GicV2Config::mmio_ranges(config),
            IrqchipConfig::GicV3(config) => GicV3Config::mmio_ranges(config),
        }
    }
}

/// # Safety
/// 操作数须按 `C` 的控制器编码，且只包含配置时校验过的目标。
#[inline(always)]
pub(crate) unsafe fn send_ipi<C: KernelConfig>(encoded_sgi: u64, local_only: bool) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: 调用方持有按本控制器编码并校验过的 SGI 操作数。
            unsafe {
                match &C::IRQCHIP {
                    IrqchipConfig::GicV2(config) => GicV2::send_ipi(config, encoded_sgi, local_only),
                    IrqchipConfig::GicV3(config) => GicV3::send_ipi(config, encoded_sgi, local_only),
                }
            }
        }
        _ => { let _ = (encoded_sgi, local_only, &C::IRQCHIP); unreachable!() }
    }
}

/// # Safety
/// 每个操作数对应一个已配置的 `GICv3` 目标组。
pub(crate) unsafe fn send_ipi_groups(operands: &[u64]) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: 调用方持有按 GICv3 编码且每组一项的操作数。
            unsafe { GicV3::send_ipi_groups(operands) }
        }
        _ => { let _ = operands; unreachable!() }
    }
}

/// 分发使用 INTID，EOI 使用确认寄存器返回的原始令牌。
#[derive(Clone, Copy)]
pub(crate) struct IrqAck {
    pub(crate) intid: u32,
    pub(super) token: u32,
}

pub(crate) unsafe fn acknowledge<C: KernelConfig>() -> IrqAck {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: IRQ 入口独占本核的确认寄存器。
            unsafe {
                match &C::IRQCHIP {
                    IrqchipConfig::GicV2(config) => GicV2::acknowledge(config),
                    IrqchipConfig::GicV3(config) => GicV3::acknowledge(config),
                }
            }
        }
        _ => { let _ = &C::IRQCHIP; unreachable!() }
    }
}

pub(crate) unsafe fn end<C: KernelConfig>(ack: IrqAck) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: ack 来自本次 IRQ 入口的确认操作。
            unsafe {
                match &C::IRQCHIP {
                    IrqchipConfig::GicV2(config) => GicV2::end(config, ack),
                    IrqchipConfig::GicV3(config) => GicV3::end(config, ack),
                }
            }
        }
        _ => { let _ = (ack.token, &C::IRQCHIP); unreachable!() }
    }
}

cfg_select! {
    all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
        use moa_time::Tick;
        use moa_uapi::{PhysAddr, PowerControlOp};

        use super::gicv2::GicV2;
        use super::gicv3::GicV3;
        use super::power::{SpiBank, suspend_with};
        use crate::config::SuspendState;
        use crate::kernel::KernelState;
        use crate::syscall::Result;

        pub(super) trait Irqchip: const MmioRanges<Self::Config> {
            type Config;
            type LocalSnapshot;

            /// 读取确认寄存器，取得当前最高优先级的待处理中断。
            unsafe fn acknowledge(config: &Self::Config) -> IrqAck;

            /// 结束本次中断处理，使用确认操作保留的原始令牌。
            unsafe fn end(config: &Self::Config, ack: IrqAck);

            /// 查询是否有待处理的中断。
            unsafe fn pending(config: &Self::Config) -> bool;

            unsafe fn set_masked(config: &Self::Config, local: usize, intid: u32, masked: bool);

            /// 查询指定中断在控制器中是否已启用。
            unsafe fn irq_enabled(config: &Self::Config, local: usize, intid: u32) -> bool;

            /// 直接发送已编码的中断号和硬件目标掩码。
            unsafe fn send_ipi(config: &Self::Config, encoded_sgi: u64, local_only: bool);

            unsafe fn save_local(config: &Self::Config, local: usize) -> Self::LocalSnapshot;

            unsafe fn quiesce_local(
                config: &Self::Config,
                local: usize,
                saved: &Self::LocalSnapshot,
            ) -> bool;

            unsafe fn restore_local(
                config: &Self::Config,
                local: usize,
                saved: &Self::LocalSnapshot,
            );

            unsafe fn save_distributor(
                config: &Self::Config,
                irq_count: usize,
                banks: &mut [SpiBank],
            ) -> u32;

            unsafe fn restore_distributor(
                config: &Self::Config,
                irq_count: usize,
                banks: &[SpiBank],
                control: u32,
            );
        }

        pub(crate) fn local_base<C: KernelConfig>(gicr: PhysAddr) -> usize {
            match &C::IRQCHIP {
                IrqchipConfig::GicV2(_) => 0,
                IrqchipConfig::GicV3(config) => GicV3::local_base(config, gicr),
            }
        }

        pub(crate) fn pending<C: KernelConfig>() -> bool {
            // SAFETY: 启动已启用本核的中断接口，读取只观察待处理状态。
            unsafe {
                match &C::IRQCHIP {
                    IrqchipConfig::GicV2(config) => GicV2::pending(config),
                    IrqchipConfig::GicV3(config) => GicV3::pending(config),
                }
            }
        }

        pub(crate) unsafe fn set_masked<C: KernelConfig>(local: usize, intid: u32, masked: bool) {
            // SAFETY: 调用方持有本核寄存器基址并已验证 INTID 的归属。
            unsafe {
                match &C::IRQCHIP {
                    IrqchipConfig::GicV2(config) => GicV2::set_masked(config, local, intid, masked),
                    IrqchipConfig::GicV3(config) => GicV3::set_masked(config, local, intid, masked),
                }
            }
        }

        pub(crate) unsafe fn suspend<C: KernelConfig>(
            kernel: &mut KernelState,
            state: &SuspendState,
            op: PowerControlOp,
            alarm: Option<&Tick>,
            enter: impl FnOnce(&mut KernelState) -> Result<i32>,
        ) -> Result<i32> {
            // SAFETY: 调用方在屏蔽 IRQ 的情况下独占内核和本地接口。
            unsafe {
                match &C::IRQCHIP {
                    IrqchipConfig::GicV2(config) => {
                        suspend_with::<GicV2>(config, kernel, state, op, alarm, enter)
                    },
                    IrqchipConfig::GicV3(config) => {
                        suspend_with::<GicV3>(config, kernel, state, op, alarm, enter)
                    },
                }
            }
        }
    }
    _ => {}
}
