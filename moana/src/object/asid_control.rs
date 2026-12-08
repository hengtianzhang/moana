// SPDX-License-Identifier: Apache-2.0
//! ASID 池的配置调用。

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
        if AsidControlOp::try_from(request.label) != Some(AsidControlOp::ConfigurePool) {
            return Err(InvocationError::new(ErrorCode::IllegalOperation));
        }
        // SAFETY: 分发已验证调用槽，配置时校验附带的池能力。
        unsafe { self.configure_asid_pool::<C>(request) }
    }
}
