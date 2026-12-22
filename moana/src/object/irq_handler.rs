// SPDX-License-Identifier: Apache-2.0
//! IRQ 处理对象、通知绑定以及中断号的领取和释放。

use core::ptr;

use moa_boot::{FIRST_LPI, FIRST_SPI};
use moa_uapi::{CapRights, ErrorCode, IrqHandlerOp, PhysAddr};

use super::Tcb;
use crate::arch;
use crate::config::KernelConfig;
use crate::kernel::{Cap, CapabilityKind, CapabilitySlot, KernelState, RawCap, spi_is_routed};
use crate::syscall::{Invocation, InvocationError, Result};

#[derive(Debug)]
#[repr(u32)]
pub(crate) enum IrqStatus {
    /// 首次启用前，或电源转换将中断转为屏蔽后。Retype 清零得到此状态。
    Disabled = 0,
    Enabled,
    /// 已降优先级，保留 IAR 原始令牌供用户 Ack 时去激活。
    AwaitingAck(u32),
}

#[derive(Debug)]
pub(crate) struct IrqState {
    pub(crate) status: IrqStatus,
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
    pub(crate) const fn is_configured(&self) -> bool {
        self.meta_private() & Self::CONFIGURED_BIT != 0
    }

    #[inline(always)]
    pub(crate) const fn try_from_configured(raw: &RawCap) -> Option<&Self> {
        if raw.has_kind_flag(CapabilityKind::IrqHandler, Self::CONFIGURED_BIT) {
            // SAFETY: 掩码比较已确认类型和配置位。
            Some(unsafe { Self::unchecked_from(raw) })
        } else {
            None
        }
    }

    const fn state<C: KernelConfig>(&self) -> *mut IrqState {
        self.as_raw().pointer::<C, _>()
    }

    const fn intid(&self) -> u32 {
        self.as_raw().data().truncate()
    }
}

impl KernelState {
    pub(super) unsafe fn configure_irq_handler<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<()> {
        request.require(1, 1)?;
        // SAFETY: 发布 IRQ 状态前验证硬件范围、归属和后备对象。
        unsafe {
            let handler: &IrqHandlerCap = request.typed_cap(0)?;
            if handler.is_configured() {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            let number = request.word(0);
            let lpi = number >= u64::from(FIRST_LPI) && !self.irq.lpis.is_empty();
            let (lines, base) = if lpi {
                (&mut *self.irq.lpis, u64::from(self.irq.lpi_base))
            } else {
                (&mut *self.irq.lines, 0)
            };
            let count = lines.len() as u64;
            let index = number.wrapping_sub(base);
            if index >= count {
                return Err(InvocationError::range(base, base + count - 1));
            }
            let index = arch::word_to_usize(arch::mask_index_for_speculation(index, count));
            let line = lines.get_unchecked_mut(index);
            let reserved = !lpi
                && (index == usize::from(C::TIMER_INTID)
                    || (C::CPU_CAP.has_pmuv3 && index == usize::from(C::PMU_INTID))
                    || (index >= FIRST_SPI && !spi_is_routed(self.irq.routed_spis, index)));
            if reserved || !line.is_null() {
                return Err(InvocationError::new(ErrorCode::RevokeFirst));
            }
            *line = handler.state::<C>();
            (*request.extra[0]).cap =
                IrqHandlerCap::new_configured(handler.as_raw().physical_address(), number)
                    .into_raw();
        }
        Ok(())
    }

    pub(crate) unsafe fn invoke_irq_handler<C: KernelConfig>(
        &mut self,
        request: &Invocation,
        handler: &IrqHandlerCap,
    ) -> Result<()> {
        if !handler.is_configured() {
            return Err(InvocationError::new(ErrorCode::IllegalOperation));
        }
        let operation = IrqHandlerOp::try_from(request.label)
            .ok_or(InvocationError::new(ErrorCode::IllegalOperation))?;
        // SAFETY: 能力保活后备对象，内部通知槽在对象存续期间地址稳定。
        unsafe {
            let state = handler.state::<C>();
            let destination = &raw mut (*state).notification;
            match operation {
                IrqHandlerOp::SetNotification => {
                    request.require(0, 1)?;
                    let notification = request.cap(0);
                    if !notification.permits(CapabilityKind::Notification, CapRights::WRITE) {
                        return Err(InvocationError::argument(ErrorCode::InvalidCapability, 1));
                    }
                    let derived = *notification;
                    self.delete_slot::<C>(request.thread, destination)?;
                    Self::insert_cap(request.extra[0], destination, derived);
                },
                IrqHandlerOp::Clear => {
                    self.delete_slot::<C>(request.thread, destination)?;
                },
                IrqHandlerOp::Ack => self.ack_irq::<C>(handler),
            }
            Ok(())
        }
    }

    #[inline(always)]
    pub(crate) unsafe fn ack_irq<C: KernelConfig>(&mut self, handler: &IrqHandlerCap) {
        if handler.intid() >= FIRST_LPI {
            return;
        }
        // SAFETY: 当前核独占由 handler 保活的 IRQ 状态和对应的 GIC 路由。
        unsafe {
            let state = &mut *handler.state::<C>();
            match state.status {
                IrqStatus::Disabled => arch::irqchip_unmask::<C>(self.cpuid(), handler.intid()),
                IrqStatus::Enabled => return,
                IrqStatus::AwaitingAck(token) => {
                    // 设备侧中断源的清除写须先于 DIR 完成。
                    moa_barrier::system_complete();
                    arch::irqchip_end::<C>(token);
                },
            }
            state.status = IrqStatus::Enabled;
        }
    }

    pub(crate) unsafe fn finalise_irq_handler<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        handler: &IrqHandlerCap,
    ) -> Result<()> {
        let intid = handler.intid();
        // SAFETY: 最后一份 handler 删除时，本核独占归属表和对应的通知槽。
        unsafe {
            let state = &mut *handler.state::<C>();
            let lpi = intid >= FIRST_LPI;
            if !lpi && !matches!(state.status, IrqStatus::Disabled) {
                arch::irqchip_mask::<C>(self.cpuid(), intid);
                if let IrqStatus::AwaitingAck(token) = state.status {
                    arch::irqchip_end::<C>(token);
                }
                state.status = IrqStatus::Disabled;
            }
            self.delete_slot::<C>(current, &raw mut state.notification)?;
            if lpi {
                self.irq.lpis[(intid - self.irq.lpi_base) as usize] = ptr::null_mut();
            } else {
                self.irq.lines[intid as usize] = ptr::null_mut();
            }
        }
        Ok(())
    }
}
