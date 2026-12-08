// SPDX-License-Identifier: Apache-2.0
//! 可独立创建、绑定和转交的 FP/SIMD 寄存器现场。

use core::mem::offset_of;
use core::ptr;

use moa_uapi::{ErrorCode, FpContextOp, UserFpContext};

use super::Tcb;
use crate::arch;
use crate::kernel::{Cap, CapabilityKind, KernelState};
use crate::syscall::{Invocation, InvocationError, Result};

/// `AArch64` 用户浮点现场和反向 TCB 绑定。全零表示初始的未绑定对象。
#[derive(Debug)]
#[repr(C, align(16))]
pub(crate) struct FpContext {
    pub(crate) user: UserFpContext,
    bound: *mut Tcb,
}

impl FpContext {
    pub(crate) const FPSR: usize = offset_of!(Self, user.fpsr);
    pub(crate) const FPCR: usize = offset_of!(Self, user.fpcr);

    /// # Safety
    /// 本核独占两个存活对象，任一方销毁前须解除绑定。
    pub(crate) unsafe fn bind(context: *mut Self, thread: *mut Tcb) -> Result<()> {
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

pub(crate) type FpContextCap = Cap<{ CapabilityKind::FpContext }>;

impl FpContextCap {
    #[inline(always)]
    pub(crate) const fn context(&self) -> *mut FpContext {
        self.as_raw().pointer()
    }
}

const _: () = {
    assert!(offset_of!(FpContext, user) == 0);
    assert!(FpContext::FPCR == FpContext::FPSR + size_of::<u32>());
    assert!(offset_of!(FpContext, bound) == 528);
    assert!(size_of::<FpContext>() == 544);
};

impl KernelState {
    pub(crate) unsafe fn detach_fp_context(&mut self, current: *mut Tcb, context: *mut FpContext) {
        // SAFETY: 调用方保活对象，先收回硬件所有权，再清除双向绑定。
        unsafe {
            let thread = (*context).bound;
            if thread.is_null() {
                return;
            }
            self.context.fp.detach(context);
            (*thread).fp = ptr::null_mut();
            (*thread).fp_used = false;
            (*context).bound = ptr::null_mut();
            self.syscall.restore_registers |= thread == current;
        }
    }

    pub(crate) unsafe fn invoke_fp_context(
        &mut self,
        request: &Invocation,
        call: bool,
    ) -> Result<()> {
        let illegal = InvocationError::new(ErrorCode::IllegalOperation);
        // SAFETY: 能力保活 FP 对象和目标 TCB，当前入口独占本核。
        unsafe {
            let context = FpContextCap::unchecked_from(&(*request.slot).cap).context();
            match FpContextOp::try_from(request.label).ok_or(illegal)? {
                FpContextOp::Bind => {
                    request.require(0, 1)?;
                    let cap = request.cap(0);
                    if !cap.is_kind(CapabilityKind::Tcb) {
                        return Err(InvocationError::argument(ErrorCode::InvalidCapability, 1));
                    }
                    FpContext::bind(context, cap.pointer())?;
                },
                FpContextOp::Unbind => {
                    if (*context).bound.is_null() {
                        return Err(illegal);
                    }
                    self.detach_fp_context(request.thread, context);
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
                        if !call {
                            return Ok(());
                        }
                        let buffer = request.register_buffer(true)?;
                        self.context.fp.snapshot(context);
                        let words = (&raw const (*context).user).cast::<u64>();
                        let message = (&raw mut (*buffer).msg).cast::<u64>();
                        ptr::copy_nonoverlapping(words.add(start), message.add(start), count);
                        return Ok(());
                    }
                    let buffer = request.register_buffer(false)?;
                    self.context.fp.detach(context);
                    self.syscall.restore_registers |= (*context).bound == request.thread;
                    let message = (&raw const (*buffer).msg).cast::<u64>();
                    let words = (&raw mut (*context).user).cast::<u64>();
                    ptr::copy_nonoverlapping(message.add(start), words.add(start), count);
                },
            }
            Ok(())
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
        let mut kernel = KernelState::test_storage();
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
            kernel.syscall.restore_registers = false;
            first.fp_used = true;
            kernel.detach_fp_context(&raw mut first, fp);
            assert!(first.fp.is_null() && !first.fp_used && kernel.syscall.restore_registers);
            FpContext::bind(fp, &raw mut second).unwrap();
            assert_eq!(second.fp, fp);
            kernel.detach_fp_context(&raw mut first, fp);
        }
    }
}
