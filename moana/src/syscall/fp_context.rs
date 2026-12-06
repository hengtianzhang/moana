// SPDX-License-Identifier: Apache-2.0
//! 可独立创建、绑定和转交的 FP/SIMD 寄存器现场。

use core::{ptr, slice};

use moa_uapi::{ErrorCode, FpContextOp, UserFpContext};

use super::ipc::load_word;
use super::{CapabilityKind, Invocation, InvocationError, KernelEntry, Tcb};
use crate::arch;
use crate::config::KernelConfig;

/// `AArch64` 用户浮点现场和反向 TCB 绑定。全零表示初始的未绑定对象。
#[derive(Debug)]
#[repr(C, align(16))]
pub(crate) struct FpContext {
    pub(crate) user: UserFpContext,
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

    assert!(offset_of!(FpContext, user) == 0);
    assert!(offset_of!(FpContext, bound) == 528);
    assert!(size_of::<FpContext>() == 544);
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

    pub(super) unsafe fn invoke_fp_context<'r>(
        &mut self,
        request: &'r Invocation,
    ) -> Result<Option<&'r [u64]>, InvocationError> {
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
                    FpContext::bind(context, cap.pointer())?;
                },
                FpContextOp::Unbind => {
                    if (*context).bound.is_null() {
                        return Err(illegal);
                    }
                    self.detach_fp_context(context);
                },
                operation @ (FpContextOp::ReadRegisters | FpContextOp::WriteRegisters) => {
                    request.require(2, 0)?;
                    let start = request.word(0);
                    let count = request.word(1);
                    if start >= UserFpContext::WORDS {
                        return Err(InvocationError::argument(ErrorCode::InvalidArgument, 0));
                    }
                    if count == 0 || count > UserFpContext::WORDS - start {
                        return Err(InvocationError::argument(ErrorCode::InvalidArgument, 1));
                    }
                    let start = arch::word_to_usize(start);
                    let count = arch::word_to_usize(count);
                    if operation == FpContextOp::ReadRegisters {
                        #[cfg(all(
                            target_arch = "aarch64",
                            target_os = "none",
                            target_abi = "softfloat"
                        ))]
                        self.context.fp.snapshot(context);
                        let words = (&raw const (*context).user).cast::<u64>();
                        return Ok(Some(slice::from_raw_parts(words.add(start), count)));
                    }
                    request.require(2 + count, 0)?;
                    #[cfg(all(
                        target_arch = "aarch64",
                        target_os = "none",
                        target_abi = "softfloat"
                    ))]
                    self.context.fp.detach(context);
                    self.syscall.restore_registers |= (*context).bound == request.thread;
                    let words = (&raw mut (*context).user).cast::<u64>();
                    let words = slice::from_raw_parts_mut(words.add(start), count);
                    let (head, tail) = words.split_at_mut(count.min(2));
                    for (index, word) in head.iter_mut().enumerate() {
                        *word = request.word(2 + index);
                    }
                    if !tail.is_empty() {
                        let buffer = (*request.thread).ipc_buffer(false);
                        let mut source = (&raw mut (*buffer).msg).cast::<u64>().add(4);
                        for word in tail {
                            *word = load_word(source);
                            source = source.add(1);
                        }
                    }
                },
            }
            Ok(None)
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
