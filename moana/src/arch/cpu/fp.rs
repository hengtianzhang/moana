// SPDX-License-Identifier: Apache-2.0
//! Lazy FP owner switch. Kernel uses softfloat internally.

use core::ptr;

use moa_uapi::UserFpContext;

use crate::kernel::KERNEL;
use crate::object::{FpContext, Tcb};

const FPEN_DISABLED: u64 = 0b00;
const FPEN_EL1_ONLY: u64 = 0b01;
const FPEN_EL0_AND_EL1: u64 = 0b11;

cfg_select! {
    all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
        const Q_PAIR_BYTES: usize = size_of::<[u128; 2]>();
        const LAST_Q_PAIR: usize = core::mem::offset_of!(UserFpContext, fpsr) - Q_PAIR_BYTES;
    },
    _ => {},
}

#[derive(Debug)]
pub(crate) struct FpRegisterState {
    owner: *mut FpContext,
    access: u64,
}

impl FpRegisterState {
    pub(crate) const fn new() -> Self {
        Self { owner: ptr::null_mut(), access: FPEN_DISABLED }
    }

    /// Enable FP access only for EL1 during startup, for the kernel to save and restore context.
    #[moa_sec_macros::init]
    pub(crate) unsafe fn init_fp(&mut self) {
        // SAFETY: This core performs exclusive initialization. The kernel uses softfloat, and Q
        // registers are only accessible after an ISB.
        unsafe {
            write_access(FPEN_EL1_ONLY);
            moa_barrier::context_sync();
            self.access = FPEN_EL1_ONLY;
        }
    }

    unsafe fn set_access(&mut self, access: u64) {
        // SAFETY: This core IRQ is disabled, CPACR is modified only here and
        // in the initialization path.
        unsafe {
            if self.access != access {
                // Both states allow EL1 access to FP. EL0 permission changes take effect through
                // context synchronization of ERET.
                write_access(access);
                self.access = access;
            }
        }
    }

    /// Release the hardware ownership of this context. The writeback can be omitted when the entire
    /// context is about to be overwritten.
    /// Returns true when ownership is dropped.
    pub(crate) unsafe fn detach(&mut self, context: *mut FpContext, writeback: bool) -> bool {
        if self.owner != context {
            return false;
        }
        // SAFETY: The caller keeps the context alive. Skipping writeback requires overwriting the
        // entire register state.
        unsafe {
            if writeback {
                save(&raw mut (*context).user);
            }
            self.owner = ptr::null_mut();
            self.set_access(FPEN_EL1_ONLY);
        }
        true
    }

    pub(crate) unsafe fn snapshot(&self, context: *mut FpContext) {
        if self.owner == context {
            // SAFETY: The caller keeps the context alive. The kernel has exclusive use of this
            // core. Saving the register state preserves hardware ownership.
            unsafe { save(&raw mut (*context).user) };
        }
    }

    #[inline(always)]
    unsafe fn acquire(&mut self, context: *mut FpContext) {
        // SAFETY: The target context is bound, and EL1 always has access to the registers.
        unsafe {
            self.set_access(FPEN_EL0_AND_EL1);
            if self.owner != context {
                self.switch_owner(context);
            }
        }
    }

    #[inline(never)]
    unsafe fn switch_owner(&mut self, context: *mut FpContext) {
        // SAFETY: This core masks exceptions, loads the new owner after saving the old context.
        unsafe {
            self.save_owner();
            self.owner = context;
            load(&raw const (*context).user);
        }
    }

    /// Write hardware registers back to their respective FP context to release this
    /// core's hardware ownership.
    pub(crate) unsafe fn save_owner(&mut self) {
        if !self.owner.is_null() {
            // SAFETY: Hardware owner is non-empty and still alive. The
            // kernel runs in softfloat mode.
            unsafe { save(&raw mut (*self.owner).user) };
        }
        self.owner = ptr::null_mut();
    }

    #[inline(always)]
    pub(crate) unsafe fn restore(&mut self, thread: *mut Tcb) {
        // SAFETY: IRQ disabled, thread address stable. Only hardware owner can directly use FP.
        unsafe {
            if (*thread).fp_used {
                self.acquire((*thread).fp);
            } else {
                self.set_access(FPEN_EL1_ONLY);
            }
        }
    }
}

#[inline(always)]
pub(crate) unsafe fn fp_exception(thread: *mut Tcb) -> bool {
    // SAFETY: FP exceptions originate from the current EL0 thread and are bound only
    // when modified on this core.
    unsafe {
        let context = (*thread).fp;
        if context.is_null() {
            return false;
        }
        KERNEL.fake_lock().context.fp.acquire(context);
        (*thread).fp_used = true;
        true
    }
}

#[inline(always)]
unsafe fn write_access(access: u64) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: The caller has exclusive access to this core's FP state. The value of access
            // is the FPEN field of CPACR_EL1.
            unsafe {
                core::arch::asm!("msr cpacr_el1, {}", in(reg) access << 20, options(nostack, preserves_flags));
            }
        },
        _ => {
            let _ = access;
            unreachable!()
        },
    }
}

#[inline(always)]
unsafe fn load(context: *const UserFpContext) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: The caller has preserved the old owner. The target context is
            // readable during recovery.
            unsafe {
                core::arch::asm!(
                    ".arch armv8-a",
                    "ldp q0, q1, [{base}, #0]",
                    "ldp q2, q3, [{base}, #32]",
                    "ldp q4, q5, [{base}, #64]",
                    "ldp q6, q7, [{base}, #96]",
                    "ldp q8, q9, [{base}, #128]",
                    "ldp q10, q11, [{base}, #160]",
                    "ldp q12, q13, [{base}, #192]",
                    "ldp q14, q15, [{base}, #224]",
                    "ldp q16, q17, [{base}, #256]",
                    "ldp q18, q19, [{base}, #288]",
                    "ldp q20, q21, [{base}, #320]",
                    "ldp q22, q23, [{base}, #352]",
                    "ldp q24, q25, [{base}, #384]",
                    "ldp q26, q27, [{base}, #416]",
                    "ldp q28, q29, [{base}, #448]",
                    "ldp q30, q31, [{base}, #{last_pair}]!",
                    "ldp {fpsr:w}, {fpcr:w}, [{base}, #{pair_bytes}]",
                    "msr fpsr, {fpsr}",
                    "msr fpcr, {fpcr}",
                    base = inout(reg) context => _,
                    fpsr = out(reg) _,
                    fpcr = out(reg) _,
                    last_pair = const LAST_Q_PAIR,
                    pair_bytes = const Q_PAIR_BYTES,
                    options(nostack, preserves_flags),
                );
            }
        },
        _ => {
            let _ = context;
            unreachable!()
        },
    }
}

#[inline(always)]
unsafe fn save(context: *mut UserFpContext) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: The caller keeps the current hardware owner's context alive and guarantees
            // exclusive write access.
            unsafe {
                core::arch::asm!(
                    ".arch armv8-a",
                    "stp q0, q1, [{base}, #0]",
                    "stp q2, q3, [{base}, #32]",
                    "stp q4, q5, [{base}, #64]",
                    "stp q6, q7, [{base}, #96]",
                    "stp q8, q9, [{base}, #128]",
                    "stp q10, q11, [{base}, #160]",
                    "stp q12, q13, [{base}, #192]",
                    "stp q14, q15, [{base}, #224]",
                    "stp q16, q17, [{base}, #256]",
                    "stp q18, q19, [{base}, #288]",
                    "stp q20, q21, [{base}, #320]",
                    "stp q22, q23, [{base}, #352]",
                    "stp q24, q25, [{base}, #384]",
                    "stp q26, q27, [{base}, #416]",
                    "stp q28, q29, [{base}, #448]",
                    "stp q30, q31, [{base}, #{last_pair}]!",
                    "mrs {fpsr}, fpsr",
                    "mrs {fpcr}, fpcr",
                    "stp {fpsr:w}, {fpcr:w}, [{base}, #{pair_bytes}]",
                    base = inout(reg) context => _,
                    fpsr = out(reg) _,
                    fpcr = out(reg) _,
                    last_pair = const LAST_Q_PAIR,
                    pair_bytes = const Q_PAIR_BYTES,
                    options(nostack, preserves_flags),
                );
            }
        },
        _ => {
            let _ = context;
            unreachable!()
        },
    }
}
