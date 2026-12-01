// SPDX-License-Identifier: Apache-2.0
//! 单个内核实例的全局状态。

use moa_sync::FakeLock;
use moa_uapi::PhysAddr;

pub(crate) struct KernelState {
    /// 由加载器分配的本核逻辑编号，进入 Rust 启动入口时填写。
    pub(crate) cpuid: u32,
    /// 本核内核镜像的物理装载基址。
    pub(crate) kernel_phys_base: PhysAddr,
}

/// 启动和异常入口独占借用，内核逻辑通过参数共享本次借用。
pub(crate) static KERNEL: FakeLock<KernelState> =
    FakeLock::new(KernelState { cpuid: 0, kernel_phys_base: PhysAddr::from(0) });
