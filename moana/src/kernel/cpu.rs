// SPDX-License-Identifier: Apache-2.0
//! CPU 拓扑和本核硬件上下文。

use moa_boot::BootCpu;

use crate::arch::{DebugRegisterState, FpRegisterState};

/// 切换用户线程时要核对的硬件状态。
#[derive(Debug)]
#[repr(C)]
pub(crate) struct CpuContext {
    pub(crate) active_mmu: u64,
    pub(crate) fp: FpRegisterState,
    pub(crate) debug: DebugRegisterState,
}

impl CpuContext {
    pub(super) const fn new() -> Self {
        Self { active_mmu: 0, fp: FpRegisterState::new(), debug: DebugRegisterState::new() }
    }
}

#[derive(Debug)]
pub(crate) struct CpuTopology {
    /// 按逻辑核号索引的常驻 CPU 启动记录。
    pub(crate) cpus: &'static [BootCpu],
}

impl CpuTopology {
    pub(super) const fn new() -> Self {
        Self { cpus: &[] }
    }
}
