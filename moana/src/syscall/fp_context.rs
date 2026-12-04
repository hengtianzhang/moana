// SPDX-License-Identifier: Apache-2.0
//! 可独立创建、绑定和转交的 FP/SIMD 寄存器现场。

use core::ptr;

use moa_uapi::{ErrorCode, FpContextOp};

use super::{CapabilityKind, Invocation, InvocationError, KernelEntry, Tcb};
use crate::config::KernelConfig;

/// 前缀供 `AArch64` 保存和恢复 Q0 至 Q31、FPSR 和 FPCR。全零表示初始的未绑定对象。
#[derive(Debug)]
#[repr(C, align(16))]
pub(crate) struct FpContext {
    registers: [u128; 32],
    fpsr: u32,
    fpcr: u32,
    bound: *mut Tcb,
}

impl FpContext {
    /// # Safety
    /// 本核独占两个存活对象，任一方销毁前须解除绑定。
    pub(crate) unsafe fn bind(context: *mut Self, thread: *mut Tcb) -> Result<(), InvocationError> {
        // SAFETY: 调用者保活目标 TCB，在建立反向链接前检查双方。
        unsafe {
            if !(*context).bound.is_null() || !(*thread).fp.is_null() {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            (*context).bound = thread;
            (*thread).fp = context;
        }
        Ok(())
    }
}

const _: () = {
    use core::mem::offset_of;

    assert!(offset_of!(FpContext, registers) == 0);
    assert!(offset_of!(FpContext, fpsr) == 512);
    assert!(offset_of!(FpContext, fpcr) == 516);
};

impl<C: KernelConfig, const RAM_BASE: u64> KernelEntry<'_, C, RAM_BASE> {
    pub(super) unsafe fn detach_fp_context(&mut self, context: *mut FpContext) {
        // SAFETY: 调用方保活对象，先收回硬件所有权，再清除双向绑定。
        unsafe {
            let thread = (*context).bound;
            if thread.is_null() {
                return;
            }
            #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
            self.context.fp.detach(context);
            (*thread).fp = ptr::null_mut();
            (*thread).fp_used = false;
            (*context).bound = ptr::null_mut();
            self.syscall.restore_registers |= thread == self.current;
        }
    }

    pub(super) unsafe fn invoke_fp_context(
        &mut self,
        request: &Invocation,
    ) -> Result<(), InvocationError> {
        let illegal = InvocationError::new(ErrorCode::IllegalOperation);
        // SAFETY: 能力保活 FP 对象和目标 TCB，当前入口独占本核。
        unsafe {
            let context = (*request.slot).cap.pointer::<FpContext>();
            match FpContextOp::try_from(request.label).ok_or(illegal)? {
                FpContextOp::Bind => {
                    request.require(0, 1)?;
                    let cap = request.cap(0);
                    if cap.kind() != CapabilityKind::Tcb {
                        return Err(InvocationError::argument(ErrorCode::InvalidCapability, 1));
                    }
                    FpContext::bind(context, cap.pointer())
                },
                FpContextOp::Unbind => {
                    if (*context).bound.is_null() {
                        return Err(illegal);
                    }
                    self.detach_fp_context(context);
                    Ok(())
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use core::mem;

    use super::{ErrorCode, FpContext, InvocationError, Tcb};
    use crate::kernel::KernelState;

    #[test]
    fn only_one_context_can_own_a_binding_and_detach_rearms_first_use() {
        let mut global = KernelState::test_storage();
        let mut kernel = KernelState::test_entry(&mut global);
        let mut first = Tcb::STOPPED;
        let mut second = Tcb::STOPPED;
        // SAFETY: 全零是 Untyped 创建的有效 FP 上下文。两个对象均由测试独占。
        let mut contexts: [FpContext; 2] = unsafe { mem::zeroed() };
        let fp = &raw mut contexts[0];
        let other = &raw mut contexts[1];
        let illegal = Err(InvocationError::new(ErrorCode::IllegalOperation));

        // SAFETY: 绑定期间所有对象均在本栈帧中存活，硬件尚未装载任何上下文。
        unsafe {
            FpContext::bind(fp, &raw mut first).unwrap();
            assert_eq!(FpContext::bind(other, &raw mut first), illegal);
            assert_eq!(FpContext::bind(fp, &raw mut second), illegal);
            assert_eq!(contexts[0].bound, &raw mut first);
            assert_eq!(first.fp, fp);
            assert!(second.fp.is_null() && contexts[1].bound.is_null());

            kernel.set_current(&raw mut first, 0);
            kernel.syscall.restore_registers = false;
            first.fp_used = true;
            kernel.detach_fp_context(fp);
            assert!(first.fp.is_null() && !first.fp_used && kernel.syscall.restore_registers);
            FpContext::bind(fp, &raw mut second).unwrap();
            assert_eq!(second.fp, fp);
            kernel.detach_fp_context(fp);
        }
    }
}
