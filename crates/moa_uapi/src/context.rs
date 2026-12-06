// SPDX-License-Identifier: Apache-2.0
//! `AArch64` 用户寄存器现场布局。

use core::mem;

use crate::MessageInfo;

/// `AArch64` 用户寄存器现场。
///
/// TCB 按现场的字下标传输。x0–x30 对应 0–30，SP、PC、SPSR 对应 31–33，
/// 保留槽对应 34，`TPIDR_EL0` 和 `TPIDRRO_EL0` 对应 35 和 36。
/// 浮点和 SIMD 现场由 [`UserFpContext`] 描述。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct UserContext {
    /// 通用寄存器 x0–x30，按编号顺序存放。
    pub x: [u64; 31],
    /// 用户栈指针。
    pub sp: u64,
    /// 恢复执行的指令地址。
    pub pc: u64,
    /// 保存的处理器状态。
    pub spsr: u64,
    /// 保留槽。内核在此保存故障指令地址。
    reserved: u64,
    /// 用户态可读写的线程寄存器，Moana 固定用作 TLS 基址。
    pub tpidr_el0: u64,
    /// EL0 只读的自定义值，初值为零，可通过目标 TCB 的寄存器接口设置。
    pub tpidrro_el0: u64,
}

impl UserContext {
    /// TCB 寄存器读写覆盖的现场字数，包含槽 34。
    pub const WORDS: u64 = (size_of::<Self>() / size_of::<u64>()) as u64;
    /// 保留槽在结构内的字节偏移。
    pub const RESERVED_OFFSET: usize = mem::offset_of!(Self, reserved);

    /// 全零的寄存器存储。
    pub const ZERO: Self =
        Self { x: [0; 31], sp: 0, pc: 0, spsr: 0, reserved: 0, tpidr_el0: 0, tpidrro_el0: 0 };
}

const _: () = {
    assert!(UserContext::WORDS <= MessageInfo::MAX_MRS);
    assert!(UserContext::RESERVED_OFFSET == 272);
    assert!(mem::offset_of!(UserContext, tpidr_el0) == 280);
    assert!(mem::offset_of!(UserContext, tpidrro_el0) == 288);
    assert!(size_of::<UserContext>() == 296);
};

/// `AArch64` 用户态浮点和 SIMD 寄存器现场。
///
/// Q0–Q31 各占两个 64 位字，低位字在前。字 64 的低 32 位是 FPSR，
/// 高 32 位是 FPCR。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[repr(C, align(16))]
pub struct UserFpContext {
    /// 128 位的 Q0–Q31，按编号排列。
    pub registers: [u128; 32],
    /// 浮点状态寄存器。
    pub fpsr: u32,
    /// 浮点控制寄存器。
    pub fpcr: u32,
}

impl UserFpContext {
    /// Q0–Q31、FPSR 和 FPCR 占用的 64 位字数。
    pub const WORDS: u64 =
        ((mem::offset_of!(Self, fpcr) + size_of::<u32>()) / size_of::<u64>()) as u64;

    /// 全零的浮点和 SIMD 寄存器存储。
    pub const ZERO: Self = Self { registers: [0; 32], fpsr: 0, fpcr: 0 };
}

const _: () = {
    assert!(mem::offset_of!(UserFpContext, registers) == 0);
    assert!(mem::offset_of!(UserFpContext, fpsr) == 512);
    assert!(mem::offset_of!(UserFpContext, fpcr) == 516);
    assert!(UserFpContext::WORDS == 65);
    assert!(UserFpContext::WORDS <= MessageInfo::MAX_MRS);
    assert!(size_of::<UserFpContext>() == 528);
};
