// SPDX-License-Identifier: Apache-2.0
//! 惰性 FP 所有者切换；内核自身使用 softfloat。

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

    /// 启动时只启用 EL1 的 FP 访问，供内核保存和恢复现场。
    #[moa_sec_macros::init]
    pub(crate) unsafe fn init_fp(&mut self) {
        // SAFETY: 本核独占初始化，内核使用 softfloat，在 ISB 后才允许访问 Q 寄存器。
        unsafe {
            write_access(FPEN_EL1_ONLY);
            moa_barrier::context_sync();
            self.access = FPEN_EL1_ONLY;
        }
    }

    unsafe fn set_access(&mut self, access: u64) {
        // SAFETY: 本核 IRQ 关闭，CPACR 只在此处和初始化路径修改。
        unsafe {
            if self.access != access {
                // 两种状态都允许 EL1 访问 FP。EL0 权限变化由 ERET 的上下文同步生效。
                write_access(access);
                self.access = access;
            }
        }
    }

    /// 释放此上下文的硬件所有权。整份现场即将被覆盖时可省略写回。
    /// 本次释放了所有权时返回 true。
    pub(crate) unsafe fn detach(&mut self, context: *mut FpContext, writeback: bool) -> bool {
        if self.owner != context {
            return false;
        }
        // SAFETY: 调用者保活上下文，省略写回时会完整覆盖现场。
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
            // SAFETY: 调用者保活上下文，内核独占本核，保存现场不改变硬件所有权。
            unsafe { save(&raw mut (*context).user) };
        }
    }

    #[inline(always)]
    unsafe fn acquire(&mut self, context: *mut FpContext) {
        // SAFETY: 目标上下文已绑定，EL1 始终可以访问寄存器。
        unsafe {
            self.set_access(FPEN_EL0_AND_EL1);
            if self.owner != context {
                self.switch_owner(context);
            }
        }
    }

    #[inline(never)]
    unsafe fn switch_owner(&mut self, context: *mut FpContext) {
        // SAFETY: 本核屏蔽异常，保存旧现场后才登记并装载新所有者。
        unsafe {
            self.save_owner();
            self.owner = context;
            load(&raw const (*context).user);
        }
    }

    /// 将硬件寄存器写回其所属的 FP 上下文，释放本核硬件所有权。
    pub(crate) unsafe fn save_owner(&mut self) {
        if !self.owner.is_null() {
            // SAFETY: 硬件所有者非空且仍存活，内核以 softfloat 运行。
            unsafe { save(&raw mut (*self.owner).user) };
        }
        self.owner = ptr::null_mut();
    }

    #[inline(always)]
    pub(crate) unsafe fn restore(&mut self, thread: *mut Tcb) {
        // SAFETY: IRQ 关闭，线程地址稳定。仅硬件所有者可直接使用 FP。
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
    // SAFETY: FP 异常来自当前 EL0 线程，绑定只在本核修改。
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
            // SAFETY: 调用者独占本核 FP 状态，access 是 CPACR_EL1 的 FPEN 字段值。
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
            // SAFETY: 调用者已保存旧所有者，目标上下文在恢复期间可读。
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
            // SAFETY: 调用者保活当前硬件所有者的上下文并保证独占写入。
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
