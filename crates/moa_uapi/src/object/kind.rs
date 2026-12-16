// SPDX-License-Identifier: Apache-2.0
//! 可由 Untyped 创建的内核对象种类。

use moa_types::repr_enum;

repr_enum! {
    /// [`UntypedOp::Retype`](crate::UntypedOp::Retype) 的目标对象种类。
    ///
    /// 编号固定，不随内核配置变化。此枚举只列出可以重类型化创建的对象，
    /// 控制能力由启动过程授予。
    /// 三种页大小都对应 [`Frame`](crate::Frame) 能力。
    pub enum ObjectType: u64, start = 0, step = 1 {
        /// Untyped 内存块，`object_arg` 为字节数。
        Untyped,
        /// 能力槽表，`object_arg` 为槽数的以 2 为底的对数。
        CNode,
        /// 线程控制块。新线程执行 FP/SIMD 指令前须绑定 [`FpContext`](crate::FpContext)。
        Tcb,
        /// 本核硬件调试上下文，槽数取决于本核实现的断点和观察点数量。
        DebugContext,
        /// 线程的 FP/SIMD 寄存器现场，来自本核私有 Untyped。
        FpContext,
        /// 同步 IPC 会合点。
        Endpoint,
        /// 异步通知对象。
        Notification,
        /// 保存调用者及调度上下文回复关系的对象。
        Reply,
        /// 调度上下文，`object_arg` 为分配的补充记录总数。
        SchedContext,
        /// 未配置的中断处理对象，由 `IrqControl` 分配 INTID 后启用。
        IrqHandler,
        /// 未配置的核间中断发送对象，大小由中断控制器和启动拓扑决定。
        IpiSignal,
        /// 未配置的 4 KiB ASID 池，由 `AsidControl` 分配 ASID 范围后启用。
        AsidPool,
        /// 地址空间的根页表。
        VSpace,
        /// 非根级页表。
        PageTable,
        /// 4 KiB 物理页。
        Page4K,
        /// 2 MiB 物理页。
        Page2M,
        /// 1 GiB 物理页。
        Page1G,
        /// 未配置的本核 `PMUv3` 计数上下文，来自私有 Untyped。
        PmuContext,
    }
}

impl ObjectType {
    /// 单个对象的最小字节大小指数，以 2 为底。
    pub const MIN_SIZE_BITS: u32 = 4;

    /// 单个对象的最大字节大小指数，以 2 为底。
    pub const MAX_SIZE_BITS: u32 = 47;
}
