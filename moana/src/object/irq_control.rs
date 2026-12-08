// SPDX-License-Identifier: Apache-2.0
//! IRQ 处理能力和 IPI 发送能力的配置调用。

use moa_uapi::{ErrorCode, IrqControlOp};

use crate::config::KernelConfig;
use crate::kernel::{Cap, CapabilityKind, KernelState};
use crate::syscall::{Invocation, InvocationError, Result};

pub(crate) type IrqControlCap = Cap<{ CapabilityKind::IrqControl }>;

impl KernelState {
    pub(crate) unsafe fn invoke_irq_control<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<()> {
        // SAFETY: 分发已验证目标槽，配置方法各自检查参数和附带能力。
        unsafe {
            match IrqControlOp::try_from(request.label) {
                Some(IrqControlOp::ConfigureHandler) => self.configure_irq_handler::<C>(request),
                Some(IrqControlOp::ConfigureIpiSignal) => self.configure_ipi_signal::<C>(request),
                None => Err(InvocationError::new(ErrorCode::IllegalOperation)),
            }
        }
    }
}
