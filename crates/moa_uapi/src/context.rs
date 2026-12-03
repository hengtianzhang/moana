// SPDX-License-Identifier: Apache-2.0
//! TCB 寄存器传输布局。

/// `AArch64` 寄存器传输的 frame 组，共 17 个 64 位字。
///
/// 包含恢复执行所需的 PC、SP、SPSR，以及下列通用寄存器。
/// [`CopyRegistersFlags::TRANSFER_FRAME`](crate::CopyRegistersFlags::TRANSFER_FRAME) 选择整组。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct FrameRegisters {
    /// 恢复执行的指令地址。
    pub pc: u64,
    /// 用户栈指针。
    pub sp: u64,
    /// 保存的处理器状态。
    pub spsr: u64,
    /// 通用寄存器 x0。
    pub x0: u64,
    /// 通用寄存器 x1。
    pub x1: u64,
    /// 通用寄存器 x2。
    pub x2: u64,
    /// 通用寄存器 x3。
    pub x3: u64,
    /// 通用寄存器 x4。
    pub x4: u64,
    /// 通用寄存器 x5。
    pub x5: u64,
    /// 通用寄存器 x6。
    pub x6: u64,
    /// 通用寄存器 x7。
    pub x7: u64,
    /// 通用寄存器 x8，包含 Moana 的 syscall 编号寄存器。
    pub x8: u64,
    /// 通用寄存器 x16。
    pub x16: u64,
    /// 通用寄存器 x17。
    pub x17: u64,
    /// 通用寄存器 x18。
    pub x18: u64,
    /// 帧指针 x29。
    pub x29: u64,
    /// 链接寄存器 x30。
    pub x30: u64,
}

impl FrameRegisters {
    /// frame 组的消息字数量。
    pub const WORDS: u64 = 17;
}

/// `AArch64` 寄存器传输的 integer 组，共 19 个 64 位字。
///
/// 包含其余通用寄存器、`TPIDR_EL0` 和 `TPIDRRO_EL0`。
/// [`CopyRegistersFlags::TRANSFER_INTEGER`](crate::CopyRegistersFlags::TRANSFER_INTEGER) 选择整组。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct IntegerRegisters {
    /// 通用寄存器 x9。
    pub x9: u64,
    /// 通用寄存器 x10。
    pub x10: u64,
    /// 通用寄存器 x11。
    pub x11: u64,
    /// 通用寄存器 x12。
    pub x12: u64,
    /// 通用寄存器 x13。
    pub x13: u64,
    /// 通用寄存器 x14。
    pub x14: u64,
    /// 通用寄存器 x15。
    pub x15: u64,
    /// 通用寄存器 x19。
    pub x19: u64,
    /// 通用寄存器 x20。
    pub x20: u64,
    /// 通用寄存器 x21。
    pub x21: u64,
    /// 通用寄存器 x22。
    pub x22: u64,
    /// 通用寄存器 x23。
    pub x23: u64,
    /// 通用寄存器 x24。
    pub x24: u64,
    /// 通用寄存器 x25。
    pub x25: u64,
    /// 通用寄存器 x26。
    pub x26: u64,
    /// 通用寄存器 x27。
    pub x27: u64,
    /// 通用寄存器 x28。
    pub x28: u64,
    /// 用户态可读写的线程寄存器，Moana 固定用作 TLS 基址。
    pub tpidr_el0: u64,
    /// 线程在 EL0 可读取的自定义值，初值为零，可通过目标 TCB 的寄存器接口设置。
    pub tpidrro_el0: u64,
}

impl IntegerRegisters {
    /// integer 组的消息字数量。
    pub const WORDS: u64 = 19;
}

/// `AArch64` 用户寄存器的传输布局，共 36 个 64 位字。
///
/// [`frame`](Self::frame) 占前 17 个字，紧接着是 [`integer`](Self::integer) 的 19 个字。
/// 两组按值连续存放，字段顺序是消息 ABI，不是内核异常入口保存现场的内存布局。
/// `ReadRegisters` 和 `WriteRegisters` 先按 frame 字段顺序，再按 integer 字段顺序传输前缀；
/// `CopyRegisters` 通过对应标志选择整组。不包含浮点与 SIMD 寄存器。
/// 默认值全零只用于构造存储，不代表可直接运行的线程现场。
/// 写入时内核清理 SPSR 等受限位，不允许通过此结构切换到特权执行状态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct UserContext {
    /// `TRANSFER_FRAME` 选择的寄存器组。
    pub frame: FrameRegisters,
    /// `TRANSFER_INTEGER` 选择的寄存器组，包含 TLS 基址。
    pub integer: IntegerRegisters,
}

impl UserContext {
    /// 完整寄存器传输所需的消息字数量。
    pub const WORDS: u64 = FrameRegisters::WORDS + IntegerRegisters::WORDS;
}
