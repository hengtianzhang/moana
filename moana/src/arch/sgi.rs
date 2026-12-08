// SPDX-License-Identifier: Apache-2.0
//! 将配置好的目标操作数写入本核的 SGI 发送接口。

use crate::config::KernelConfig;

pub(crate) const SGI_TARGET_LIST: u64 = u16::MAX as u64;

/// 编码一个核的 Aff3、Aff2、Aff1、RS 和核在目标列表中的位。
pub(crate) const fn sgi_target(affinity: u64) -> u64 {
    ((affinity >> 32) & 255) << 48
        | ((affinity >> 16) & 255) << 32
        | ((affinity >> 8) & 255) << 16
        | ((affinity & 255) >> 4) << 44
        | 1 << (affinity & 15)
}

/// # Safety
/// `operand` 须按 `C` 的 GIC 版本编码，并只选择已校验的启动核。
#[inline(always)]
pub(crate) unsafe fn send_sgi<C: KernelConfig>(operand: u64, local_only: bool) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use super::gic::distributor;
            use crate::config::IrqchipConfig;

            moa_barrier::inner_store_complete();
            if matches!(C::IRQCHIP, IrqchipConfig::GicV2 { .. }) {
                // SAFETY: 分发器已映射，操作数包含已编码的目标掩码及编号。
                unsafe { moa_mmio::writel_relaxed(distributor::<C>() + 0xf00, operand.truncate()) };
                moa_barrier::system_complete();
            } else {
                // SAFETY: GICv3 系统寄存器接口已经启用。
                unsafe { write_sgi(operand) };
                moa_barrier::context_sync();
                if !local_only {
                    moa_barrier::system_complete();
                }
            }
        }
        _ => { let _ = (operand, local_only, &C::IRQCHIP); unreachable!() }
    }
}

/// # Safety
/// 本板型须使用 `GICv3`。每个操作数对应一个已校验的目标组。
pub(crate) unsafe fn send_sgi_groups(operands: &[u64]) {
    moa_barrier::inner_store_complete();
    for &operand in operands {
        // SAFETY: 接口已启用，亲和组对应已配置的启动核。
        unsafe { write_sgi(operand) };
    }
    moa_barrier::context_sync();
    moa_barrier::system_complete();
}

#[inline(always)]
unsafe fn write_sgi(operand: u64) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: 调用方保证 GICv3 接口已启用且操作数有效。
            unsafe { core::arch::asm!("msr icc_sgi1r_el1, {}", in(reg) operand, options(nostack)) };
        }
        _ => { let _ = operand; unreachable!() }
    }
}
