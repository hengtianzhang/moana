// SPDX-License-Identifier: Apache-2.0
//! 将 EL0 同步异常和 `SError` 转为内核故障或恢复执行。

use moa_uapi::FaultLabel;

use super::dispatch::finish;
use super::{TrapFrame, exit, status};
use crate::arch::cpu::DebugException;
use crate::arch::{self, cpu, regs, timer};
use crate::config::KernelConfig;
use crate::kernel::KERNEL;
use crate::object::{Tcb, ThreadState};

#[moa_sec_macros::trap]
pub(super) extern "C" fn handle_user_exception<C: KernelConfig>(class: u64, esr: u64) -> ! {
    // SAFETY: 异常入口已保存通用寄存器，系统寄存器仍属于当前线程。
    unsafe {
        let current = Tcb::current();
        TrapFrame::save_user_system(&raw mut (*current).frame);
        if matches!(class, status::ESR_EC_LEL_DABT | status::ESR_EC_LEL_IABT) {
            let instruction = u64::from(class == status::ESR_EC_LEL_IABT);
            fault::<C>(current, FaultLabel::Vm, &[regs::far_el1(), esr, instruction])
        }
        handle_non_vm_exception::<C>(current, class, esr)
    }
}

// 浮点和调试异常需要额外的现场处理，避免在 VM 故障路径上为其保存寄存器。
#[inline(never)]
unsafe fn handle_non_vm_exception<C: KernelConfig>(current: *mut Tcb, class: u64, esr: u64) -> ! {
    // SAFETY: 用户异常入口已保存整数现场，当前 TCB 始终由本核独占。
    unsafe {
        if class == status::ESR_EC_FP_ASIMD && cpu::fp_exception(current) {
            exit::return_to_current(current);
        }
        let Some(class) = DebugException::try_from(class) else {
            fault::<C>(current, FaultLabel::UserException, &[esr, 0, 0])
        };
        if let Some(details) = cpu::debug_exception(current, class, esr) {
            fault::<C>(current, FaultLabel::Debug, &details);
        }
        exit::return_to_stepping_thread(current)
    }
}

#[moa_sec_macros::trap]
pub(super) extern "C" fn handle_user_serror() -> ! {
    if !status::serror_can_resume() {
        arch::__halt();
    }
    // SAFETY: EL0 异常入口已屏蔽异常并保存当前线程的通用寄存器。
    unsafe { exit::return_to_current(Tcb::current()) }
}

unsafe fn fault<C: KernelConfig>(current: *mut Tcb, label: FaultLabel, details: &[u64; 3]) -> ! {
    unsafe {
        let mut k = KERNEL.fake_lock();
        let pc = (*current).frame.user.pc;
        k.account::<C>(current, timer::counter());
        if (*current).state == ThreadState::Runnable {
            k.raise_exception::<C>(current, label, pc, details);
        }
        finish::<C>(&mut k, current)
    }
}
