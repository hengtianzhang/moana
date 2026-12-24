// SPDX-License-Identifier: Apache-2.0
//! Configuration calls for IRQ handling capability and IPI sending capability.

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
        // SAFETY: Distribute verified target slots, configuring methods to individually validate
        // parameters and attached capability.
        unsafe {
            match IrqControlOp::try_from(request.label) {
                Some(IrqControlOp::ConfigureHandler) => self.configure_irq_handler::<C>(request),
                Some(IrqControlOp::ConfigureIpiSignal) => self.configure_ipi_signal::<C>(request),
                None => Err(InvocationError::new(ErrorCode::IllegalOperation)),
            }
        }
    }
}
