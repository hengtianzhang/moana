// SPDX-License-Identifier: Apache-2.0
//! 核间中断发送能力及配置时编码的目标组。

use core::slice;

use moa_uapi::{CapRights, ErrorCode, IpiNumber, PhysAddr};

use crate::arch::{self, SGI_TARGET_LIST};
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
        matches!(C::IRQCHIP, IrqchipConfig::GicV2 { .. })
            || self.meta_private() & Self::GROUPS_BIT == 0
    }

    /// # Safety
    /// 能力须已配置并保活目标操作数。
    #[inline(always)]
    pub(crate) unsafe fn signal<C: KernelConfig>(&self) {
        // SAFETY: 配置调用把单组操作数写入能力，把多组操作数写入后备内存。
        unsafe {
            let data = self.as_raw().data();
            if self.is_single_group::<C>() {
                arch::send_sgi::<C>(data, self.meta_private() & Self::LOCAL_ONLY_BIT != 0);
            } else {
                let operands = slice::from_raw_parts(
                    self.as_raw().pointer::<u64>(),
                    arch::word_to_usize(data),
                );
                arch::send_sgi_groups(operands);
            }
        }
    }
}

impl KernelState {
    #[moa_sec_macros::init]
    pub(crate) fn init_ipi<C: KernelConfig>(&mut self, irqchip_data: &[u8]) {
        let cpus = self.topology.cpus;
        match C::IRQCHIP {
            IrqchipConfig::GicV2 { .. } => {
                self.irq.sgi_targets[..cpus.len()].copy_from_slice(irqchip_data);
                self.irq.sgi_groups = 1;
            },
            IrqchipConfig::GicV3 { .. } => {
                assert!(irqchip_data.is_empty());
                for (index, cpu) in cpus.iter().enumerate() {
                    let group = arch::sgi_target(cpu.affinity) & !SGI_TARGET_LIST;
                    if !cpus[..index].iter().any(|previous| {
                        arch::sgi_target(previous.affinity) & !SGI_TARGET_LIST == group
                    }) {
                        self.irq.sgi_groups += 1;
                    }
                }
            },
        }
    }

    pub(super) unsafe fn configure_ipi_signal<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<()> {
        let cpus = self.topology.cpus;
        let words = cpus.len().div_ceil(64);
        let length = 1 + words;
        request.require(length, 1)?;
        let invalid_mask = InvocationError::argument(ErrorCode::InvalidArgument, 1);
        if request.length != length || words == 0 {
            return Err(invalid_mask);
        }
        // SAFETY: Retype 已分配本拓扑所需的存储，未配置时该能力没有副本。
        unsafe {
            let signal: &IpiSignalCap = request.typed_cap(0)?;
            if signal.is_configured() {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            let Some(number) = IpiNumber::try_from(request.word(0)) else {
                return Err(InvocationError::range(0, 15));
            };
            let last = request.word(length - 1);
            let tail = cpus.len() % 64;
            if tail != 0 && last >> tail != 0 {
                return Err(invalid_mask);
            }

            let physical = signal.as_raw().physical_address();
            let configured = match C::IRQCHIP {
                IrqchipConfig::GicV2 { .. } => {
                    if last == 0 {
                        return Err(invalid_mask);
                    }
                    let mut mask = last;
                    let mut targets = 0;
                    while mask != 0 {
                        targets |= self.irq.sgi_targets[mask.trailing_zeros() as usize];
                        mask &= mask - 1;
                    }
                    let operand = u64::from(targets) << 16 | number.value();
                    IpiSignalCap::new_configured(physical, operand, false)
                },
                IrqchipConfig::GicV3 { .. } => {
                    let base = signal.as_raw().pointer::<u64>();
                    let mut count = 0;
                    let mut local_only = true;
                    for word in 0..words {
                        let mut mask =
                            if word == words - 1 { last } else { request.word(1 + word) };
                        while mask != 0 {
                            let cpu = word * 64 + mask.trailing_zeros() as usize;
                            mask &= mask - 1;
                            local_only &= cpu == self.cpuid;
                            let operand =
                                arch::sgi_target(cpus[cpu].affinity) | number.value() << 24;
                            let group = operand & !SGI_TARGET_LIST;
                            let groups = slice::from_raw_parts_mut(base, count);
                            if let Some(existing) = groups
                                .iter_mut()
                                .find(|existing| **existing & !SGI_TARGET_LIST == group)
                            {
                                *existing |= operand;
                            } else {
                                base.add(count).write(operand);
                                count += 1;
                            }
                        }
                    }
                    match count {
                        0 => return Err(invalid_mask),
                        1 => IpiSignalCap::new_configured(physical, base.read(), local_only),
                        _ => IpiSignalCap::new_grouped(physical, count),
                    }
                },
            };
            (*request.extra[0]).cap = configured.into_raw();
        }
        Ok(())
    }
}
