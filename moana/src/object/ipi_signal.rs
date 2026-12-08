// SPDX-License-Identifier: Apache-2.0
//! 核间中断发送能力及目标掩码。

use moa_uapi::{CapRights, ErrorCode, IpiNumber, PhysAddr};

use crate::config::KernelConfig;
use crate::kernel::{Cap, CapabilityKind, KernelState, RawCap};
use crate::syscall::{Invocation, InvocationError};

/// 向已校验的 CPU 集合发送指定 SGI 的能力。
pub(crate) type IpiSignalCap = Cap<{ CapabilityKind::IpiSignal }>;

impl IpiSignalCap {
    const CONFIGURED_BIT: u8 = 1 << 6;

    /// # Safety
    /// 物理地址须指向为本能力分配的独占目标掩码存储。
    pub(crate) const unsafe fn new_unconfigured(physical: PhysAddr) -> Self {
        // SAFETY: 调用方保证独占存储有效，目标掩码尚未发布。
        unsafe { Self::new_with_rights_phys(CapRights::ALL, physical) }
    }

    /// # Safety
    /// 物理地址须指向已填写并校验的目标掩码。
    pub(crate) const unsafe fn new_configured(physical: PhysAddr, number: IpiNumber) -> Self {
        // SAFETY: 调用方保证目标掩码有效，IpiNumber 已限制 SGI 编号范围。
        unsafe { Self::new(CapRights::WRITE, Self::CONFIGURED_BIT, physical, number.value()) }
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

    const fn sgi_number(&self) -> u8 {
        self.as_raw().data().truncate()
    }

    pub(crate) const fn target_mask(&self) -> *const u64 {
        self.as_raw().pointer::<u64>().cast_const()
    }
}

impl KernelState {
    pub(super) unsafe fn configure_ipi_signal(
        &mut self,
        request: &Invocation,
    ) -> Result<(), InvocationError> {
        let words = self.topology.cpus.len().div_ceil(64);
        let length = 1 + words;
        request.require(length, 1)?;
        if request.length != length || words == 0 {
            return Err(InvocationError::argument(ErrorCode::InvalidArgument, 1));
        }
        // SAFETY: Retype 已按启动核数分配掩码存储，未配置时该能力没有副本。
        unsafe {
            let signal: &IpiSignalCap = request.typed_cap(0)?;
            if signal.is_configured() {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            let Some(number) = IpiNumber::try_from(request.word(0)) else {
                return Err(InvocationError::range(0, 15));
            };
            let last = request.word(length - 1);
            let tail = self.topology.cpus.len() % 64;
            if tail != 0 && last >> tail != 0 {
                return Err(InvocationError::argument(ErrorCode::InvalidArgument, 1));
            }
            // 校验过的尾字只读取一次。此存储独占且尚未发布，空掩码不会创建能力。
            let dest = signal.target_mask().cast_mut();
            let mut any = last != 0;
            for index in 0..words - 1 {
                let word = request.word(1 + index);
                any |= word != 0;
                dest.add(index).write(word);
            }
            if !any {
                return Err(InvocationError::argument(ErrorCode::InvalidArgument, 1));
            }
            dest.add(words - 1).write(last);
            (*request.extra[0]).cap =
                IpiSignalCap::new_configured(signal.as_raw().physical_address(), number).into_raw();
        }
        Ok(())
    }

    #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
    pub(crate) unsafe fn signal_ipi<C: KernelConfig>(&self, cap: &IpiSignalCap) {
        // SAFETY: 能力持有发放时验证的非空掩码，尾字的有效位均对应已配置的核。
        unsafe {
            for word in 0..self.topology.cpus.len().div_ceil(64) {
                let mut mask = cap.target_mask().add(word).read();
                while mask != 0 {
                    let bit = mask.trailing_zeros() as usize;
                    mask &= mask - 1;
                    self.send_ipi_to::<C>(cap, word * 64 + bit);
                }
            }
        }
    }

    pub(crate) unsafe fn send_ipi_to<C: KernelConfig>(&self, cap: &IpiSignalCap, cpu: usize) {
        let number = cap.sgi_number();
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                // SAFETY: 调用方从能力的已验证掩码取得目标核编号。
                unsafe {
                    self.irq.gic.send_ipi::<C>(
                        number,
                        self.topology.cpus,
                        cpu,
                        cpu == self.cpuid,
                    );
                }
            }
            _ => { let _ = (self, number, cpu, &C::IRQCHIP); unreachable!() }
        }
    }
}
