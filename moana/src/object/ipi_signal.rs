// SPDX-License-Identifier: Apache-2.0
//! 核间中断发送能力及配置时编码的目标组。

use core::{iter, slice};

use moa_uapi::{CapRights, ErrorCode, IpiNumber, PhysAddr};

use crate::arch;
use crate::config::{IrqchipConfig, KernelConfig};
use crate::kernel::{Cap, CapabilityKind, KernelState, RawCap};
use crate::syscall::{Invocation, InvocationError, Result};

/// 向已校验的 CPU 集合发送指定 SGI 的能力。
pub(crate) type IpiSignalCap = Cap<{ CapabilityKind::IpiSignal }>;

impl IpiSignalCap {
    const CONFIGURED_BIT: u8 = 1 << 6;
    const GROUPS_BIT: u8 = 1 << 5;
    const LOCAL_ONLY_BIT: u8 = 1 << 4;

    /// # Safety
    /// 物理地址须指向为本能力分配的独占存储。
    pub(crate) const unsafe fn new_unconfigured(physical: PhysAddr) -> Self {
        // SAFETY: 调用方保证独占存储有效，能力尚未发布。
        unsafe { Self::new_with_rights_phys(CapRights::NONE, physical) }
    }

    /// # Safety
    /// `operand` 须按本板型的 GIC 编码。`local_only` 只能用于本核独占的目标。
    pub(crate) const unsafe fn new_configured(
        physical: PhysAddr,
        operand: u64,
        local_only: bool,
    ) -> Self {
        let private = Self::CONFIGURED_BIT | if local_only { Self::LOCAL_ONLY_BIT } else { 0 };
        // SAFETY: 调用方保证编码有效，物理地址保留对象身份。
        unsafe { Self::new(CapRights::NONE, private, physical, operand) }
    }

    /// # Safety
    /// 后备地址须保存 `count` 个已校验的 `GICv3` 发送操作数，且 `count` 大于一。
    const unsafe fn new_grouped(physical: PhysAddr, count: usize) -> Self {
        // SAFETY: 配置调用先写入所有已校验的亲和组，随后发布能力。
        unsafe {
            Self::new(
                CapRights::NONE,
                Self::CONFIGURED_BIT | Self::GROUPS_BIT,
                physical,
                count as u64,
            )
        }
    }

    #[inline(always)]
    pub(crate) const fn is_configured(&self) -> bool {
        self.meta_private() & Self::CONFIGURED_BIT != 0
    }

    #[inline(always)]
    pub(crate) const fn try_from_configured(raw: &RawCap) -> Option<&Self> {
        match Self::checked_from(raw) {
            Some(cap) if cap.is_configured() => Some(cap),
            _ => None,
        }
    }

    #[inline(always)]
    pub(crate) const fn is_single_group<C: KernelConfig>(&self) -> bool {
        matches!(C::IRQCHIP, IrqchipConfig::GicV2(_)) || self.meta_private() & Self::GROUPS_BIT == 0
    }

    #[inline(always)]
    pub(crate) const fn group_count<C: KernelConfig>(&self) -> u64 {
        if self.is_single_group::<C>() { 1 } else { self.as_raw().data() }
    }

    /// # Safety
    /// 能力须已配置并保活目标操作数。
    #[inline(always)]
    pub(crate) unsafe fn signal<C: KernelConfig>(&self) {
        // SAFETY: 配置调用把单组操作数写入能力，把多组操作数写入后备内存。
        unsafe {
            let data = self.as_raw().data();
            if self.is_single_group::<C>() {
                let local_only = self.meta_private() & Self::LOCAL_ONLY_BIT != 0;
                arch::irqchip_send_ipi::<C>(slice::from_ref(&data), local_only);
            } else {
                let operands = slice::from_raw_parts(
                    self.as_raw().pointer::<u64>(),
                    arch::word_to_usize(data),
                );
                arch::irqchip_send_ipi::<C>(operands, false);
            }
        }
    }
}

impl KernelState {
    #[moa_sec_macros::init]
    pub(crate) fn init_ipi<C: KernelConfig>(&mut self, irqchip_data: &[u8]) {
        self.irq.sgi_groups = arch::irqchip_init_ipi::<C>(
            self.topology.cpus,
            irqchip_data,
            &mut self.irq.sgi_targets,
        );
    }

    pub(super) unsafe fn configure_ipi_signal<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<()> {
        const WORD_BITS: usize = u64::BITS as usize;
        let cpus = self.topology.cpus;
        let words = if matches!(C::IRQCHIP, IrqchipConfig::GicV2(_)) {
            1
        } else {
            cpus.len().div_ceil(WORD_BITS)
        };
        let length = 1 + words;
        request.require(length, 1)?;
        let invalid_mask = InvocationError::argument(ErrorCode::InvalidArgument, 1);
        if request.length != length || words == 0 {
            return Err(invalid_mask);
        }
        // SAFETY: Retype 已分配并清零本拓扑所需的存储，未配置时该能力没有副本。
        unsafe {
            let signal: &IpiSignalCap = request.typed_cap(0)?;
            if signal.is_configured() {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            let Some(number) = IpiNumber::try_from(request.word(0)) else {
                return Err(InvocationError::range(0, 15));
            };
            let last = request.word(length - 1);
            let tail = cpus.len() % WORD_BITS;
            if tail != 0 && last >> tail != 0 {
                return Err(invalid_mask);
            }

            let mut word = 1;
            let mut mask = if words == 1 { last } else { request.word(word) };
            let local_word = 1 + self.cpuid / WORD_BITS;
            let local_bit = 1 << (self.cpuid % WORD_BITS);
            let mut local_only = matches!(C::IRQCHIP, IrqchipConfig::GicV3(_))
                && (mask == 0 || (word == local_word && mask == local_bit));
            let selected = iter::from_fn(|| {
                while mask == 0 {
                    if matches!(C::IRQCHIP, IrqchipConfig::GicV2(_)) || word == words {
                        return None;
                    }
                    word += 1;
                    mask = if word == words { last } else { request.word(word) };
                    local_only &= mask == 0 || (word == local_word && mask == local_bit);
                }
                let base = if matches!(C::IRQCHIP, IrqchipConfig::GicV2(_)) {
                    0
                } else {
                    (word - 1) * WORD_BITS
                };
                let cpu = base + mask.trailing_zeros() as usize;
                mask &= mask - 1;
                Some(cpu)
            });
            let operands =
                slice::from_raw_parts_mut(signal.as_raw().pointer::<u64>(), self.irq.sgi_groups);
            let count = arch::irqchip_encode_ipi::<C>(
                number,
                selected,
                cpus,
                &self.irq.sgi_targets,
                operands,
            );
            let physical = signal.as_raw().physical_address();
            let configured = match count {
                0 => return Err(invalid_mask),
                1 => IpiSignalCap::new_configured(physical, operands[0], local_only),
                _ => IpiSignalCap::new_grouped(physical, count),
            };
            (*request.extra[0]).cap = configured.into_raw();
        }
        Ok(())
    }
}
