// SPDX-License-Identifier: Apache-2.0
//! 单核中断归属、通知能力保活及确认。

use core::ptr;

use moa_uapi::{CapRights, ErrorCode, IpiNumber, IrqControlOp, IrqHandlerOp, PhysAddr};

use super::Tcb;
use crate::arch;
use crate::config::KernelConfig;
use crate::kernel::{Cap, CapabilityKind, CapabilitySlot, KernelState, RawCap};
use crate::syscall::{Invocation, InvocationError};

#[derive(Debug)]
pub(crate) struct IrqState {
    /// 自上次交付以来，handler 已经请求 GIC 使能此中断。
    pub(crate) enabled_by_ack: bool,
    pub(crate) notification: CapabilitySlot,
}

pub(crate) type IrqHandlerCap = Cap<{ CapabilityKind::IrqHandler }>;

impl IrqHandlerCap {
    const CONFIGURED_BIT: u8 = 1 << 6;

    /// # Safety
    /// 物理地址须指向独占的 IRQ 状态对象。
    pub(crate) const unsafe fn new_unconfigured(physical: PhysAddr) -> Self {
        // SAFETY: 调用方保证后备对象有效，IRQ 尚未登记。
        unsafe { Self::new_with_rights_phys(CapRights::ALL, physical) }
    }

    /// # Safety
    /// 必须先将 IRQ 状态对象登记到指定 INTID。
    const unsafe fn new_configured(physical: PhysAddr, intid: u64) -> Self {
        // SAFETY: 调用方保证地址和 INTID 对应已登记的 IRQ 状态。
        unsafe { Self::new(CapRights::ALL, Self::CONFIGURED_BIT, physical, intid) }
    }

    #[inline(always)]
    const fn is_configured(&self) -> bool {
        self.meta_private() & Self::CONFIGURED_BIT != 0
    }

    #[inline(always)]
    pub(crate) const fn try_from_configured(raw: &RawCap) -> Option<&Self> {
        match Self::checked_from(raw) {
            Some(cap) if cap.is_configured() => Some(cap),
            _ => None,
        }
    }

    const fn state(&self) -> *mut IrqState {
        self.as_raw().pointer()
    }

    const fn intid(&self) -> u32 {
        self.as_raw().data().truncate()
    }
}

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
    pub(crate) unsafe fn invoke_irq<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<(), InvocationError> {
        // SAFETY: dispatch 保证目标槽有效，后续操作分别验证消息与能力。
        unsafe {
            let cap = &(*request.slot).cap;
            if cap.is_kind(CapabilityKind::IrqControl) {
                return match IrqControlOp::try_from(request.label) {
                    Some(IrqControlOp::ConfigureHandler) => {
                        self.configure_irq_handler::<C>(request)
                    },
                    Some(IrqControlOp::ConfigureIpiSignal) => self.configure_ipi_signal(request),
                    None => Err(InvocationError::new(ErrorCode::IllegalOperation)),
                };
            }
            let handler = IrqHandlerCap::try_from_configured(cap)
                .ok_or_else(|| InvocationError::new(ErrorCode::IllegalOperation))?;
            self.invoke_irq_handler::<C>(request, handler)
        }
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
                        cpu == self.topology.cpuid,
                    );
                }
            }
            _ => { let _ = (self, number, cpu, &C::IRQCHIP); unreachable!() }
        }
    }

    unsafe fn configure_irq_handler<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<(), InvocationError> {
        request.require(1, 1)?;
        // SAFETY: 发布 IRQ 状态前验证硬件范围、归属和后备对象。
        unsafe {
            let handler: &IrqHandlerCap = request.typed_cap(0)?;
            if handler.is_configured() {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            let number = request.word(0);
            if number >= u64::from(C::IRQCHIP.irq_count()) {
                return Err(InvocationError::range(0, u64::from(C::IRQCHIP.irq_count()) - 1));
            }
            let index = arch::word_to_usize(number);
            if index == usize::from(C::TIMER_INTID)
                || (index >= 32 && !self.irq.spi_is_routed(index))
                || !self.irq.lines[index].is_null()
            {
                return Err(InvocationError::new(ErrorCode::RevokeFirst));
            }
            self.irq.lines[index] = handler.state();
            (*request.extra[0]).cap =
                IrqHandlerCap::new_configured(handler.as_raw().physical_address(), number)
                    .into_raw();
        }
        Ok(())
    }

    unsafe fn configure_ipi_signal(&mut self, request: &Invocation) -> Result<(), InvocationError> {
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

    unsafe fn invoke_irq_handler<C: KernelConfig>(
        &mut self,
        request: &Invocation,
        handler: &IrqHandlerCap,
    ) -> Result<(), InvocationError> {
        let operation = IrqHandlerOp::try_from(request.label)
            .ok_or(InvocationError::new(ErrorCode::IllegalOperation))?;
        // SAFETY: 能力保活后备对象，内部通知槽在对象存续期间地址稳定。
        unsafe {
            let state = handler.state();
            let destination = &raw mut (*state).notification;
            match operation {
                IrqHandlerOp::SetNotification => {
                    request.require(0, 1)?;
                    let notification = request.cap(0);
                    if !notification.is_kind(CapabilityKind::Notification)
                        || !notification.rights().contains(CapRights::WRITE)
                    {
                        return Err(InvocationError::argument(ErrorCode::InvalidCapability, 1));
                    }
                    let derived = Self::derive_cap(request.extra[0], notification)?;
                    self.delete_slot::<C>(request.thread, destination)?;
                    Self::insert_cap(request.extra[0], destination, derived);
                },
                IrqHandlerOp::Clear => {
                    self.delete_slot::<C>(request.thread, destination)?;
                },
                IrqHandlerOp::Ack => {
                    #[cfg(all(
                        target_arch = "aarch64",
                        target_os = "none",
                        target_abi = "softfloat"
                    ))]
                    {
                        self.ack_irq::<C>(handler);
                    }
                    #[cfg(not(all(
                        target_arch = "aarch64",
                        target_os = "none",
                        target_abi = "softfloat"
                    )))]
                    return Err(InvocationError::new(ErrorCode::IllegalOperation));
                },
            }
            Ok(())
        }
    }

    #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
    pub(crate) unsafe fn ack_irq<C: KernelConfig>(&mut self, handler: &IrqHandlerCap) {
        // SAFETY: 当前核独占由 handler 保活的 IRQ 状态和对应的 GIC 路由。
        unsafe {
            let state = handler.state();
            if !(*state).enabled_by_ack {
                self.irq.gic.mask_irq::<C>(handler.intid(), false);
                (*state).enabled_by_ack = true;
            }
        }
    }

    pub(crate) unsafe fn finalise_irq<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        handler: &IrqHandlerCap,
    ) -> Result<(), InvocationError> {
        let irq = handler.intid();
        // SAFETY: 最后一份 handler 删除时，本核独占归属表和对应的通知槽。
        unsafe {
            #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
            {
                self.irq.gic.mask_irq::<C>(irq, true);
            }
            let state = handler.state();
            self.delete_slot::<C>(current, &raw mut (*state).notification)?;
            self.irq.lines[irq as usize] = ptr::null_mut();
        }
        Ok(())
    }
}
