// SPDX-License-Identifier: Apache-2.0
//! 单核中断归属、通知能力保活及确认。

use core::ptr;

use moa_align::floor_log2;
use moa_uapi::{CapRights, ErrorCode, IrqControlOp, IrqHandlerOp};

use super::capability::lookup_empty_slot;
use super::{
    Capability, CapabilityKind, CapabilitySlot, Invocation, InvocationError, KernelEntry,
    Notification, Tcb,
};
use crate::config::KernelConfig;

impl<C: KernelConfig, const RAM_BASE: u64> KernelEntry<'_, C, RAM_BASE> {
    pub(crate) unsafe fn invoke_irq(
        &mut self,
        request: &Invocation,
    ) -> Result<(), InvocationError> {
        // SAFETY: dispatch 保证目标槽有效，后续操作分别验证消息与能力。
        unsafe {
            let cap = &(*request.slot).cap;
            match cap.kind() {
                CapabilityKind::IrqControl => self.issue_irq(request),
                CapabilityKind::IrqHandler => {
                    self.invoke_irq_handler(request, usize::try_from(cap.data()).unwrap())
                },
                _ => Err(InvocationError::new(ErrorCode::IllegalOperation)),
            }
        }
    }

    #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
    pub(super) unsafe fn signal_ipi(&self, cap: &Capability) {
        // SAFETY: 能力持有发放时验证的非空掩码，尾字的有效位均对应已配置的核。
        unsafe {
            for word in 0..self.topology.cpus.len().div_ceil(64) {
                let mut mask = cap.pointer::<u64>().add(word).read();
                while mask != 0 {
                    let bit = mask.trailing_zeros() as usize;
                    mask &= mask - 1;
                    self.send_ipi_to(cap, word * 64 + bit);
                }
            }
        }
    }

    #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
    pub(super) unsafe fn send_ipi_to(&self, cap: &Capability, cpu: usize) {
        // SAFETY: 调用方从能力的已验证掩码取得目标核编号。
        unsafe {
            self.irq.gic.send_ipi::<C>(
                u8::try_from(cap.data()).unwrap(),
                self.topology.cpus,
                cpu,
                cpu == self.topology.cpuid,
            );
        }
    }

    unsafe fn issue_irq(&mut self, request: &Invocation) -> Result<(), InvocationError> {
        let operation = IrqControlOp::try_from(request.label)
            .ok_or(InvocationError::new(ErrorCode::IllegalOperation))?;
        if operation == IrqControlOp::IssueIpiSignal {
            // SAFETY: 请求的能力槽已解析且由本核独占。
            return unsafe { self.issue_ipi(request) };
        }
        request.require(3, 1)?;
        // SAFETY: 在修改归属或插入能力前核对硬件范围、归属和目标槽。
        unsafe {
            let number = request.word(0);
            if number >= u64::from(C::IRQCHIP.irq_count()) {
                return Err(InvocationError::range(0, u64::from(C::IRQCHIP.irq_count()) - 1));
            }
            let index = usize::try_from(number).unwrap();
            if self.irq.lines[index].claimed || self.irq.lines[index].reserved {
                return Err(InvocationError::new(ErrorCode::RevokeFirst));
            }
            let slot = lookup_empty_slot(request.cap(0), request.word(1), request.word(2))?;
            let cap = Capability::new(
                CapabilityKind::IrqHandler,
                number,
                number,
                CapRights::ALL,
                0,
                false,
            );
            self.irq.lines[index].claimed = true;
            Self::insert_cap(request.slot, slot, cap);
        }
        Ok(())
    }

    unsafe fn issue_ipi(&mut self, request: &Invocation) -> Result<(), InvocationError> {
        let words = self.topology.cpus.len().div_ceil(64);
        request.require(3 + words, 2)?;
        if request.length != 3 + words || words == 0 {
            return Err(InvocationError::argument(ErrorCode::InvalidArgument, 3));
        }
        // SAFETY: 两个附带能力槽由当前线程保活。所有检查都先于写入 Untyped。
        unsafe {
            let number = request.word(0);
            if number > 15 {
                return Err(InvocationError::range(0, 15));
            }
            let bytes = (words * 8).next_power_of_two().max(16);
            let (memory, start) = Self::require_untyped(request, bytes as u64)?;
            let slot = lookup_empty_slot(request.cap(1), request.word(1), request.word(2))?;
            let first = usize::try_from(IrqControlOp::IPI_MASK_START).unwrap();
            let last = request.word(first + words - 1);
            let tail = self.topology.cpus.len() % 64;
            if tail != 0 && last >> tail != 0 {
                return Err(InvocationError::argument(ErrorCode::InvalidArgument, 3));
            }
            // 校验过的尾字只读取一次。此存储独占且尚未发布，空掩码不会创建能力。
            let dest = (start + RAM_BASE) as *mut u64;
            let mut any = last != 0;
            for index in 0..words - 1 {
                let word = request.word(first + index);
                any |= word != 0;
                dest.add(index).write(word);
            }
            if !any {
                return Err(InvocationError::argument(ErrorCode::InvalidArgument, 3));
            }
            dest.add(words - 1).write(last);
            (*request.extra[0]).cap = memory.with_data(bytes as u64);
            let cap = Capability::new(
                CapabilityKind::IpiSignal,
                start,
                number,
                CapRights::WRITE,
                u8::try_from(floor_log2(bytes)).unwrap(),
                false,
            );
            Self::insert_cap(request.extra[0], slot, cap);
        }
        Ok(())
    }

    unsafe fn invoke_irq_handler(
        &mut self,
        request: &Invocation,
        irq: usize,
    ) -> Result<(), InvocationError> {
        let operation = IrqHandlerOp::try_from(request.label)
            .ok_or(InvocationError::new(ErrorCode::IllegalOperation))?;
        // SAFETY: handler 只能通过本核的唯一归属表创建，内部槽地址始终稳定。
        unsafe {
            let destination = ptr::from_mut(&mut self.irq.lines[irq].notification);
            match operation {
                IrqHandlerOp::SetNotification => {
                    request.require(0, 1)?;
                    let notification = request.cap(0);
                    if notification.kind() != CapabilityKind::Notification
                        || !notification.rights().contains(CapRights::WRITE)
                    {
                        return Err(InvocationError::argument(ErrorCode::InvalidCapability, 1));
                    }
                    let derived = Self::derive_cap(request.extra[0], notification)?;
                    self.delete_slot(destination)?;
                    Self::insert_cap(request.extra[0], destination, derived);
                },
                IrqHandlerOp::Clear => self.delete_slot(destination)?,
                IrqHandlerOp::Ack => {
                    #[cfg(all(
                        target_arch = "aarch64",
                        target_os = "none",
                        target_abi = "softfloat"
                    ))]
                    {
                        self.ack_irq(irq);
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
    pub(super) unsafe fn ack_irq(&mut self, irq: usize) {
        if !self.irq.lines[irq].enabled_by_ack {
            // SAFETY: 只有本核已领取的 handler 能到达此处。
            unsafe { self.irq.gic.mask_irq::<C>(u32::try_from(irq).unwrap(), false) };
            self.irq.lines[irq].enabled_by_ack = true;
        }
    }

    pub(crate) unsafe fn finalise_irq(
        &mut self,
        _slot: *mut CapabilitySlot,
        cap: &Capability,
        final_cap: bool,
    ) -> Result<(), InvocationError> {
        if !final_cap {
            return Ok(());
        }
        let irq = usize::try_from(cap.data()).unwrap();
        // SAFETY: 最后一份 handler 删除时，本核独占归属表和对应的通知槽。
        unsafe {
            #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
            {
                self.irq.gic.mask_irq::<C>(u32::try_from(irq).unwrap(), true);
            }
            let notification = ptr::from_mut(&mut self.irq.lines[irq].notification);
            self.delete_slot(notification)?;
            self.irq.lines[irq].claimed = false;
            self.irq.lines[irq].enabled_by_ack = false;
        }
        Ok(())
    }

    /// 屏蔽已交付中断并发送通知，然后执行 MCS 调度出口。
    ///
    /// # Safety
    ///
    /// 异常入口已保存当前现场；所有对象、内部能力槽和队列由本核独占。
    pub(crate) unsafe fn handle_irq(&mut self, irq: u32, now: u64) -> *mut Tcb {
        // SAFETY: 入口保证对象有效，通知能力的 MDB 关系保持对象存活。
        unsafe {
            self.account(now);
            if irq < C::IRQCHIP.irq_count() {
                #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
                {
                    self.irq.gic.mask_irq::<C>(irq, true);
                }
                if let Ok(index) = usize::try_from(irq)
                    && let Some(state) = self.irq.lines.get_mut(index)
                {
                    state.enabled_by_ack = false;
                    let notification = &state.notification.cap;
                    if state.claimed && notification.kind() == CapabilityKind::Notification {
                        let target = notification.pointer::<Notification>();
                        let badge = notification.data();
                        self.send_signal(target, badge);
                    }
                }
            }
            self.finish_schedule(now)
        }
    }
}
