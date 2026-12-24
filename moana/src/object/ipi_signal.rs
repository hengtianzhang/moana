// SPDX-License-Identifier: Apache-2.0
//! Target group for encoding the interprocessor interrupt send capability and its configuration.

use core::{iter, slice};

use moa_uapi::{CapRights, ErrorCode, IpiNumber, PhysAddr};

use crate::arch;
use crate::config::{IrqchipConfig, KernelConfig};
use crate::kernel::{Cap, CapabilityKind, KernelState};
use crate::syscall::{Invocation, InvocationError, Result};

/// Send a specified SGI capability to the validated CPU set.
pub(crate) type IpiSignalCap = Cap<{ CapabilityKind::IpiSignal }>;

impl IpiSignalCap {
    const CONFIGURED_BIT: u8 = 1 << 6;
    const GROUPS_BIT: u8 = 1 << 5;
    const LOCAL_ONLY_BIT: u8 = 1 << 4;

    /// # Safety
    ///
    /// The physical address must point to exclusively allocated storage
    /// assigned to this capability.
    pub(crate) const unsafe fn new_unconfigured(physical: PhysAddr) -> Self {
        // SAFETY: The caller guarantees exclusive access to valid storage, and the capability has
        // not yet been published.
        unsafe { Self::new_with_rights_phys(CapRights::NONE, physical) }
    }

    /// # Safety
    ///
    /// The `operand` must follow the GIC encoding specified by this board. The `local_only` flag is
    /// only valid for targets exclusively accessible by this core.
    pub(crate) const unsafe fn new_configured(
        physical: PhysAddr,
        operand: u64,
        local_only: bool,
    ) -> Self {
        let private = Self::CONFIGURED_BIT | if local_only { Self::LOCAL_ONLY_BIT } else { 0 };
        // SAFETY: The caller guarantees valid encoding, and the physical address
        // preserves object identity.
        unsafe { Self::new(CapRights::NONE, private, physical, operand) }
    }

    /// # Safety
    ///
    /// The backing address must point to `count` validated `GICv3` send operands, where `count` is
    /// greater than one.
    const unsafe fn new_grouped(physical: PhysAddr, count: usize) -> Self {
        // SAFETY: Configuration call first writes all validated affinity groups,
        // then publishes capability.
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
    pub(crate) const fn is_single_group<C: KernelConfig>(&self) -> bool {
        matches!(C::IRQCHIP, IrqchipConfig::GicV2(_)) || self.meta_private() & Self::GROUPS_BIT == 0
    }

    #[inline(always)]
    pub(crate) const fn group_count<C: KernelConfig>(&self) -> u64 {
        if self.is_single_group::<C>() { 1 } else { self.as_raw().data() }
    }

    /// # Safety
    ///
    /// The capability must be configured and keep the target operands alive.
    #[inline(always)]
    pub(crate) unsafe fn signal<C: KernelConfig>(&self) {
        // SAFETY: The configuration call stores a single group's operand in the capability. For
        // multiple groups it stores the operands in backing memory.
        unsafe {
            let data = self.as_raw().data();
            if self.is_single_group::<C>() {
                let local_only = self.meta_private() & Self::LOCAL_ONLY_BIT != 0;
                arch::irqchip_send_ipi::<C>(slice::from_ref(&data), local_only);
            } else {
                let operands = slice::from_raw_parts(
                    self.as_raw().pointer::<C, u64>(),
                    arch::word_to_usize(data),
                );
                arch::irqchip_send_ipi::<C>(operands, false);
            }
        }
    }
}

impl KernelState {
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
        if request.length() != length || words == 0 {
            return Err(invalid_mask);
        }
        // SAFETY: Retype allocates and zero-initializes storage required for this topology, and no
        // copy of the capability exists when not configured.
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
            let local_word = 1 + self.cpuid() / WORD_BITS;
            let local_bit = 1 << (self.cpuid() % WORD_BITS);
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
                slice::from_raw_parts_mut(signal.as_raw().pointer::<C, u64>(), self.irq.sgi_groups);
            let count = arch::irqchip_encode_ipi::<C>(
                number,
                selected,
                self.irq.irqchip_data,
                self.irq.sgi_targets,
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
