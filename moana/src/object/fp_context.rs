// SPDX-License-Identifier: Apache-2.0
//! A FP/SIMD register context that can be independently created, bound, and transferred.

use core::ptr;

use moa_uapi::{ErrorCode, FpContextOp, UserFpContext};

use super::Tcb;
use crate::arch;
use crate::config::KernelConfig;
use crate::kernel::{Cap, CapabilityKind, KernelState};
use crate::syscall::{Invocation, InvocationError, Result};

/// `AArch64` user floating-point context and reverse TCB binding. All zeros represent
/// the initial unbound object.
#[derive(Debug)]
#[repr(C, align(16))]
pub(crate) struct FpContext {
    pub(crate) user: UserFpContext,
    bound: *mut Tcb,
}

impl FpContext {
    /// # Safety
    ///
    /// This core exclusively owns two live objects. Binding must be unbound prior to the
    /// destruction of either.
    pub(crate) unsafe fn bind(context: *mut Self, thread: *mut Tcb) -> Result<()> {
        // SAFETY: The caller keeps the target TCB alive. Check both sides before
        // establishing the back link.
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
    pub(crate) const fn context<C: KernelConfig>(&self) -> *mut FpContext {
        self.as_raw().pointer::<C, _>()
    }
}

impl KernelState {
    /// Unbind. Returns false if the context was not originally bound.
    pub(crate) unsafe fn detach_fp_context(
        &mut self,
        current: *mut Tcb,
        context: *mut FpContext,
    ) -> bool {
        // SAFETY: The caller keeps the object alive. Reclaim hardware ownership
        // before clearing both links.
        unsafe {
            let thread = (*context).bound;
            if thread.is_null() {
                return false;
            }
            self.context.fp.detach(context, true);
            (*thread).fp = ptr::null_mut();
            (*thread).fp_used = false;
            (*context).bound = ptr::null_mut();
            self.syscall.restore_registers |= thread == current;
        }
        true
    }

    pub(crate) unsafe fn invoke_fp_context<C: KernelConfig>(
        &mut self,
        request: &Invocation,
        call: bool,
    ) -> Result<()> {
        let illegal = InvocationError::new(ErrorCode::IllegalOperation);
        // SAFETY: Capabilities keep the FP object and target TCB alive. This kernel entry has
        // exclusive access to the core.
        unsafe {
            let context = FpContextCap::unchecked_from(&(*request.slot).cap).context::<C>();
            match FpContextOp::try_from(request.label).ok_or(illegal)? {
                FpContextOp::Bind => {
                    request.require(0, 1)?;
                    let cap = request.cap(0);
                    if !cap.is_kind(CapabilityKind::Tcb) {
                        return Err(InvocationError::argument(ErrorCode::InvalidCapability, 1));
                    }
                    FpContext::bind(context, cap.pointer::<C, _>())?;
                },
                FpContextOp::Unbind => {
                    if !self.detach_fp_context(request.thread, context) {
                        return Err(illegal);
                    }
                },
                FpContextOp::ReadRegisters => {
                    if !call {
                        return Ok(());
                    }
                    let (start, count) = register_range(request)?;
                    let buffer = request.register_buffer(true)?;
                    self.context.fp.snapshot(context);
                    let words = (&raw const (*context).user).cast::<u64>();
                    let message = (&raw mut (*buffer).msg).cast::<u64>();
                    copy_words(words.add(start), message.add(start), count);
                },
                FpContextOp::WriteRegisters => {
                    let (start, count) = register_range(request)?;
                    let buffer = request.register_buffer(false)?;
                    // Range verified. When context is full, the start must be zero.
                    let writeback = count != arch::word_to_usize(UserFpContext::WORDS);
                    if self.context.fp.detach(context, writeback)
                        && (*context).bound == request.thread
                    {
                        self.syscall.restore_registers = true;
                    }
                    let message = (&raw const (*buffer).msg).cast::<u64>();
                    let words = (&raw mut (*context).user).cast::<u64>();
                    copy_words(message.add(start), words.add(start), count);
                },
            }
            Ok(())
        }
    }
}

#[inline(always)]
unsafe fn register_range(request: &Invocation) -> Result<(usize, usize)> {
    request.require(2, 0)?;
    // SAFETY: The request length includes both the start point and the count.
    let (start, count) = unsafe { (request.word(0), request.word(1)) };
    if start >= UserFpContext::WORDS {
        return Err(InvocationError::argument(ErrorCode::InvalidArgument, 0));
    }
    if count == 0 || count > UserFpContext::WORDS - start {
        return Err(InvocationError::argument(ErrorCode::InvalidArgument, 1));
    }
    let start = arch::mask_index_for_speculation(start, UserFpContext::WORDS);
    let count = arch::mask_index_for_speculation(count, UserFpContext::WORDS - start + 1);
    Ok((arch::word_to_usize(start), arch::word_to_usize(count)))
}

#[inline(always)]
const unsafe fn copy_words(source: *const u64, dest: *mut u64, count: usize) {
    // SAFETY: Caller verifies both ranges are valid, aligned, and non-overlapping.
    unsafe {
        if count == 1 {
            ptr::copy_nonoverlapping(source, dest, 1);
        } else {
            ptr::copy_nonoverlapping(source, dest, count);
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
        let mut first = Tcb::new();
        let mut second = Tcb::new();
        // SAFETY: Zero is a valid FP context created by Untyped. Both objects are
        // exclusively owned by the test.
        let mut contexts: [FpContext; 2] = unsafe { mem::zeroed() };
        let fp = &raw mut contexts[0];
        let other = &raw mut contexts[1];
        let illegal = Err(InvocationError::new(ErrorCode::IllegalOperation));

        // SAFETY: During binding, all objects remain live within this stack frame, and hardware has
        // not yet loaded any context.
        unsafe {
            FpContext::bind(fp, &raw mut first).unwrap();
            assert_eq!(FpContext::bind(other, &raw mut first), illegal);
            assert_eq!(FpContext::bind(fp, &raw mut second), illegal);
            assert_eq!(contexts[0].bound, &raw mut first);
            assert_eq!(first.fp, fp);
            assert!(second.fp.is_null() && contexts[1].bound.is_null());
            kernel.syscall.restore_registers = false;
            first.fp_used = true;
            assert!(kernel.detach_fp_context(&raw mut first, fp));
            assert!(first.fp.is_null() && !first.fp_used && kernel.syscall.restore_registers);
            assert!(!kernel.detach_fp_context(&raw mut first, fp));
            FpContext::bind(fp, &raw mut second).unwrap();
            assert_eq!(second.fp, fp);
            assert!(kernel.detach_fp_context(&raw mut first, fp));
        }
    }
}
