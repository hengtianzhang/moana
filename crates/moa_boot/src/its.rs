// SPDX-License-Identifier: Apache-2.0
//! ITS 寄存器、启动记录和命令格式。

use moa_sizes::Sizes;
use moa_uapi::{PhysAddr, PhysRange};

/// GICR 的 LPI 属性表基址寄存器。
pub const GICR_PROPBASER: usize = 0x70;
/// GICR 的 LPI pending 表基址寄存器。
pub const GICR_PENDBASER: usize = 0x78;
/// GICR 的物理 LPI 启用位。
pub const GICR_ENABLE_LPIS: u32 = 1;
/// 声明 pending 表已清零。
pub const GICR_PENDBASER_PTZ: u64 = 1 << 62;

/// ITS 控制寄存器。
pub const GITS_CTLR: usize = 0;
/// ITS 硬件能力寄存器。
pub const GITS_TYPER: usize = 0x08;
/// ITS 命令队列基址寄存器。
pub const GITS_CBASER: usize = 0x80;
/// ITS 命令队列写位置寄存器。
pub const GITS_CWRITER: usize = 0x88;
/// ITS 命令队列读位置寄存器。
pub const GITS_CREADR: usize = 0x90;
/// ITS 硬件表基址寄存器的首个偏移。
pub const GITS_BASER: usize = 0x100;
/// ITS 硬件表基址寄存器数量。
pub const GITS_BASER_COUNT: usize = 8;
/// ITS 启用位。
pub const GITS_ENABLE: u32 = 1;
/// ITS 立即停用控制位。
pub const GITS_IMMEDIATE_DISABLE: u32 = 1 << 1;
/// ITS 静止状态位。
pub const GITS_QUIESCENT: u32 = 1 << 31;
/// 基址寄存器的有效位。
pub const GITS_TABLE_VALID: u64 = 1 << 63;

/// ITS 内部 Collection 数量。
pub const fn its_hardware_collections(typer: u64) -> usize {
    ((typer >> 24) & 0xff) as usize
}

/// 活动 ITS 的恢复记录。
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct BootIts {
    /// ITS MMIO 物理基址。
    pub base: PhysAddr,
    /// 队列头部的内部 Collection 恢复命令字节数。
    pub restore_bytes: u64,
}

impl BootIts {
    /// 启动记录大小。
    pub const BYTES: u32 = 16;

    /// ITS 寄存器窗口大小。
    pub const MMIO_BYTES: u64 = u64::SZ_128K;

    /// ITS 寄存器窗口。
    #[inline]
    pub const fn mmio(&self) -> PhysRange {
        PhysRange::from(self.base, Self::MMIO_BYTES)
    }
}

const _: () = assert!(size_of::<BootIts>() == BootIts::BYTES as usize);

/// ITS 命令队列中的小端记录。
#[derive(Debug)]
#[repr(transparent)]
pub struct ItsCommand([u64; 4]);

impl ItsCommand {
    /// 单条命令的队列占用字节数。
    pub const BYTES: u64 = size_of::<Self>() as u64;

    /// 编码命令记录。
    #[inline(always)]
    pub fn new(command: u64, argument: u64, target: u64) -> Self {
        Self([command, argument, target, 0].map(u64::to_le))
    }

    /// 将 Collection 绑定到目标重分发器。
    #[inline(always)]
    pub fn map_collection(collection: u64, target: u64) -> Self {
        Self::new(0x09, 0, (1 << 63) | target | collection)
    }

    /// 失效目标 Collection 的 LPI 配置缓存。
    #[inline(always)]
    pub fn invalidate_collection(collection: u64) -> Self {
        Self::new(0x0d, 0, collection)
    }

    /// 同步对目标重分发器的操作。
    #[inline(always)]
    pub fn sync(target: u64) -> Self {
        Self::new(0x05, 0, target)
    }
}
