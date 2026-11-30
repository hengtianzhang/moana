// SPDX-License-Identifier: Apache-2.0

use core::mem::offset_of;

/// EL0 的整数寄存器现场。ELR 保留硬件返回地址，SVC 的指令地址为 ELR 减 4。
#[repr(C, align(16))]
pub(super) struct TrapFrame {
    pub(super) x: [u64; 31],
    pub(super) sp_el0: u64,
    pub(super) elr_el1: u64,
    pub(super) spsr_el1: u64,
    /// 用户态同步异常对应的指令地址，或 IRQ、`SError` 发生时硬件记录的返回地址。
    pub(super) fault_ip: u64,
    pub(super) tpidr_el0: u64,
    pub(super) tpidrro_el0: u64,
}

// 汇编从 SP 开始成对保存通用寄存器，最后一对是 x30 和 SP_EL0。
const _: () = assert!(offset_of!(TrapFrame, x) == 0);
const _: () = assert!(offset_of!(TrapFrame, sp_el0) == 31 * size_of::<u64>());
const _: () = assert!(offset_of!(TrapFrame, spsr_el1) == offset_of!(TrapFrame, elr_el1) + 8);
const _: () = assert!(offset_of!(TrapFrame, tpidrro_el0) == offset_of!(TrapFrame, tpidr_el0) + 8);
