// SPDX-License-Identifier: Apache-2.0
//! 单个内核实例的全局状态。

use moa_sync::FakeLock;

pub(crate) struct KernelState {
    /// 本核内核镜像的虚拟基址减去物理装载基址，启动时写入一次。
    pub(crate) kimage_voffset: u64,
    /// 由加载器分配的本核逻辑编号，进入 Rust 启动入口时填写。
    pub(crate) cpuid: u32,
}

/// 启动和异常入口独占借用，内核逻辑通过参数共享本次借用。
pub(crate) static KERNEL: FakeLock<KernelState> =
    FakeLock::new(KernelState { kimage_voffset: 0, cpuid: 0 });
