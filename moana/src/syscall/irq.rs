// SPDX-License-Identifier: Apache-2.0
//! 单核中断归属、通知能力保活及确认。

use core::ptr;

use moa_uapi::{CapRights, ErrorCode, IrqControlOp, IrqHandlerOp};

use super::{
    Capability, CapabilityKind, CapabilitySlot, Invocation, InvocationError, Notification, Tcb,
};
use crate::arch;
use crate::config::KernelConfig;
use crate::kernel::KernelState;

#[derive(Debug)]
pub(crate) struct IrqState {
    /// 自上次交付以来，handler 已经请求 GIC 使能此中断。
    enabled_by_ack: bool,
    notification: CapabilitySlot,
}

impl KernelState {
    pub(crate) unsafe fn invoke_irq<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        request: &Invocation,
    ) -> Result<(), InvocationError> {
        // SAFETY: dispatch 保证目标槽有效，后续操作分别验证消息与能力。
        unsafe {
            let cap = &(*request.slot).cap;
            match cap.kind() {
                CapabilityKind::IrqControl => match IrqControlOp::try_from(request.label) {
                    Some(IrqControlOp::ConfigureHandler) => {
                        self.configure_irq_handler::<C>(request)
                    },
                    Some(IrqControlOp::ConfigureIpiSignal) => self.configure_ipi_signal(request),
                    None => Err(InvocationError::new(ErrorCode::IllegalOperation)),
                },
                CapabilityKind::IrqHandler => self.invoke_irq_handler::<C, RAM_BASE>(request, cap),
                _ => Err(InvocationError::new(ErrorCode::IllegalOperation)),
            }
        }
    }

    #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
    pub(super) unsafe fn signal_ipi<C: KernelConfig>(&self, cap: &Capability) {
        // SAFETY: 能力持有发放时验证的非空掩码，尾字的有效位均对应已配置的核。
        unsafe {
            for word in 0..self.topology.cpus.len().div_ceil(64) {
                let mut mask = cap.pointer::<u64>().add(word).read();
                while mask != 0 {
                    let bit = mask.trailing_zeros() as usize;
                    mask &= mask - 1;
                    self.send_ipi_to::<C>(cap, word * 64 + bit);
                }
            }
        }
    }

    pub(super) unsafe fn send_ipi_to<C: KernelConfig>(&self, cap: &Capability, cpu: usize) {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                // SAFETY: 调用方从能力的已验证掩码取得目标核编号。
                unsafe {
                    self.irq.gic.send_ipi::<C>(
                        cap.data().truncate(),
                        self.topology.cpus,
                        cpu,
                        cpu == self.topology.cpuid,
                    );
                }
            }
            _ => { let _ = (self, cap, cpu, &C::IRQCHIP); unreachable!() }
        }
    }

    unsafe fn configure_irq_handler<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<(), InvocationError> {
        request.require(1, 1)?;
        // SAFETY: 发布 IRQ 状态前验证硬件范围、归属和后备对象。
        unsafe {
            let handler = request.unconfigured_cap(
                CapabilityKind::UnconfiguredIrqHandler,
                CapabilityKind::IrqHandler,
            )?;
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
            let state = handler.pointer::<IrqState>();
            let cap = Capability::new(
                CapabilityKind::IrqHandler,
                handler.address(),
                number,
                CapRights::ALL,
                0,
                false,
            );
            self.irq.lines[index] = state;
            (*request.extra[0]).cap = cap;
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
            let signal = request.unconfigured_cap(
                CapabilityKind::UnconfiguredIpiSignal,
                CapabilityKind::IpiSignal,
            )?;
            let number = request.word(0);
            if number > 15 {
                return Err(InvocationError::range(0, 15));
            }
            let last = request.word(length - 1);
            let tail = self.topology.cpus.len() % 64;
            if tail != 0 && last >> tail != 0 {
                return Err(InvocationError::argument(ErrorCode::InvalidArgument, 1));
            }
            // 校验过的尾字只读取一次。此存储独占且尚未发布，空掩码不会创建能力。
            let dest = signal.pointer::<u64>();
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
            (*request.extra[0]).cap = Capability::new(
                CapabilityKind::IpiSignal,
                signal.address(),
                number,
                CapRights::WRITE,
                0,
                false,
            );
        }
        Ok(())
    }

    unsafe fn invoke_irq_handler<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        request: &Invocation,
        handler: &Capability,
    ) -> Result<(), InvocationError> {
        let operation = IrqHandlerOp::try_from(request.label)
            .ok_or(InvocationError::new(ErrorCode::IllegalOperation))?;
        // SAFETY: 能力保活后备对象，内部通知槽在对象存续期间地址稳定。
        unsafe {
            let state = handler.pointer::<IrqState>();
            let destination = &raw mut (*state).notification;
            match operation {
                IrqHandlerOp::SetNotification => {
                    request.require(0, 1)?;
                    let notification = request.cap(0);
                    if notification.kind() != CapabilityKind::Notification
                        || !notification.rights().contains(CapRights::WRITE)
                    {
                        return Err(InvocationError::argument(ErrorCode::InvalidCapability, 1));
                    }
                    let derived = Self::derive_cap::<RAM_BASE>(request.extra[0], notification)?;
                    self.delete_slot::<C, RAM_BASE>(request.thread, destination)?;
                    Self::insert_cap(request.extra[0], destination, derived);
                },
                IrqHandlerOp::Clear => {
                    self.delete_slot::<C, RAM_BASE>(request.thread, destination)?;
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
    pub(super) unsafe fn ack_irq<C: KernelConfig>(&mut self, handler: &Capability) {
        // SAFETY: 当前核独占由 handler 保活的 IRQ 状态和对应的 GIC 路由。
        unsafe {
            let state = handler.pointer::<IrqState>();
            if !(*state).enabled_by_ack {
                self.irq.gic.mask_irq::<C>(handler.data().truncate(), false);
                (*state).enabled_by_ack = true;
            }
        }
    }

    pub(crate) unsafe fn finalise_irq<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        current: *mut Tcb,
        handler: &Capability,
    ) -> Result<(), InvocationError> {
        let irq = handler.data().truncate::<u32>();
        // SAFETY: 最后一份 handler 删除时，本核独占归属表和对应的通知槽。
        unsafe {
            #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
            {
                self.irq.gic.mask_irq::<C>(irq, true);
            }
            let state = handler.pointer::<IrqState>();
            self.delete_slot::<C, RAM_BASE>(current, &raw mut (*state).notification)?;
            self.irq.lines[irq as usize] = ptr::null_mut();
        }
        Ok(())
    }

    /// 屏蔽已交付中断并发送通知，然后执行 MCS 调度出口。
    ///
    /// # Safety
    ///
    /// 异常入口已保存当前现场；所有对象、内部能力槽和队列由本核独占。
    pub(crate) unsafe fn handle_irq<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        current: *mut Tcb,
        irq: u32,
        now: u64,
    ) -> *mut Tcb {
        // SAFETY: 入口保证对象有效，通知能力的 MDB 关系保持对象存活。
        unsafe {
            self.account::<C, RAM_BASE>(current, now);
            if let Some(&state) = self.irq.lines.get(irq as usize) {
                #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
                {
                    self.irq.gic.mask_irq::<C>(irq, true);
                }
                if !state.is_null() {
                    (*state).enabled_by_ack = false;
                    let notification = &(*state).notification.cap;
                    if notification.kind() == CapabilityKind::Notification {
                        let target = notification.pointer::<Notification>();
                        let badge = notification.data();
                        self.send_signal(target, badge);
                    }
                }
            }
            self.finish_schedule::<C, RAM_BASE>(current, now)
        }
    }
}
