// SPDX-License-Identifier: Apache-2.0
//! 内核运行期使用的 CPU 拓扑。

use moa_boot::BootCpu;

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
