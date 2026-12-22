// SPDX-License-Identifier: Apache-2.0
//! 根任务启动信息、初始能力和物理内存描述。

use core::sync::atomic::{AtomicUsize, Ordering};

pub use moa_uapi::{
    BootLpis, BootMemory, BootMemoryKind, BootSlots, BootTable, HwCap, InitialCap, PhysAddr,
    PhysRange, RootBootInfo,
};

static BOOTARG: AtomicUsize = AtomicUsize::new(0);

/// 返回 `_start` 收到的原始启动参数，从构造函数开始可用。
/// 根任务的参数是 [`RootBootInfo`] 的地址。
pub fn bootarg() -> usize {
    BOOTARG.load(Ordering::Relaxed)
}

pub(crate) fn set_bootarg(argument: usize) {
    BOOTARG.store(argument, Ordering::Relaxed);
}
