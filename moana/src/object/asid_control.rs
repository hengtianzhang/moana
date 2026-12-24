// SPDX-License-Identifier: Apache-2.0
//! Configuration call for ASID pool.

use moa_uapi::{AsidControlOp, ErrorCode};

use crate::config::KernelConfig;
use crate::kernel::{Cap, CapabilityKind, KernelState};
use crate::syscall::{Invocation, InvocationError, Result};

pub(crate) type AsidControlCap = Cap<{ CapabilityKind::AsidControl }>;

impl KernelState {
    pub(crate) unsafe fn invoke_asid_control<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<()> {
        if request.label != AsidControlOp::ConfigurePool.value() {
            return Err(InvocationError::new(ErrorCode::IllegalOperation));
        }
        // SAFETY: Distribute validated call slots, verifying the pool capability
        // attached during configuration.
        unsafe { self.configure_asid_pool::<C>(request) }
    }
}
