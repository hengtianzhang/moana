// SPDX-License-Identifier: Apache-2.0
//! 本核 `PMUv3` 事件、测量范围和能力操作。

use moa_types::{newtype, repr_enum};

use crate::{Cap, Tcb};

newtype! {
    /// Arm PMU 的 16 位事件编号。
    ///
    /// 命名常量对应 PMCEID 覆盖的通用事件，具体支持情况由本核通告。
    /// 可用 `from` 传入其他编号，调用者须依据实际 CPU 的手册确认用途和支持情况。
    pub struct PmuEvent(u16);
}

impl PmuEvent {
    // Arm 架构定义的 PMCEID 基础事件。
    /// 软件写入触发的递增，内核不开放此事件。
    pub const SW_INCR: Self = Self::from(0x0000);
    /// 一级指令缓存填充。
    pub const L1I_CACHE_REFILL: Self = Self::from(0x0001);
    /// 一级指令 TLB 填充。
    pub const L1I_TLB_REFILL: Self = Self::from(0x0002);
    /// 一级数据缓存填充。
    pub const L1D_CACHE_REFILL: Self = Self::from(0x0003);
    /// 一级数据缓存访问。
    pub const L1D_CACHE: Self = Self::from(0x0004);
    /// 一级数据 TLB 填充。
    pub const L1D_TLB_REFILL: Self = Self::from(0x0005);
    /// 已退休的加载指令。
    pub const LD_RETIRED: Self = Self::from(0x0006);
    /// 已退休的存储指令。
    pub const ST_RETIRED: Self = Self::from(0x0007);
    /// 已退休的指令。
    pub const INST_RETIRED: Self = Self::from(0x0008);
    /// 进入异常。
    pub const EXC_TAKEN: Self = Self::from(0x0009);
    /// 从异常返回。
    pub const EXC_RETURN: Self = Self::from(0x000a);
    /// 已退休的上下文标识寄存器写入。
    pub const CID_WRITE_RETIRED: Self = Self::from(0x000b);
    /// 已退休的程序计数器写入。
    pub const PC_WRITE_RETIRED: Self = Self::from(0x000c);
    /// 已退休的立即数分支。
    pub const BR_IMMED_RETIRED: Self = Self::from(0x000d);
    /// 已退休的过程返回指令。
    pub const BR_RETURN_RETIRED: Self = Self::from(0x000e);
    /// 已退休的非对齐加载或存储指令。
    pub const UNALIGNED_LDST_RETIRED: Self = Self::from(0x000f);
    /// 推测执行中预测失败或未预测的分支。
    pub const BR_MIS_PRED: Self = Self::from(0x0010);
    /// 处理器周期，使用专用周期计数器。
    pub const CPU_CYCLES: Self = Self::from(0x0011);
    /// 推测执行中可预测的分支。
    pub const BR_PRED: Self = Self::from(0x0012);
    /// 数据内存访问。
    pub const MEM_ACCESS: Self = Self::from(0x0013);
    /// 一级指令缓存访问。
    pub const L1I_CACHE: Self = Self::from(0x0014);
    /// 一级数据缓存写回。
    pub const L1D_CACHE_WB: Self = Self::from(0x0015);
    /// 二级数据缓存访问。
    pub const L2D_CACHE: Self = Self::from(0x0016);
    /// 二级数据缓存填充。
    pub const L2D_CACHE_REFILL: Self = Self::from(0x0017);
    /// 二级数据缓存写回。
    pub const L2D_CACHE_WB: Self = Self::from(0x0018);
    /// 总线访问。
    pub const BUS_ACCESS: Self = Self::from(0x0019);
    /// 本地内存错误。
    pub const MEMORY_ERROR: Self = Self::from(0x001a);
    /// 推测执行的操作。
    pub const INST_SPEC: Self = Self::from(0x001b);
    /// 已退休的翻译表基址寄存器写入。
    pub const TTBR_WRITE_RETIRED: Self = Self::from(0x001c);
    /// 总线周期。
    pub const BUS_CYCLES: Self = Self::from(0x001d);
    /// 前一个计数器溢出，内核不开放此事件。
    pub const CHAIN: Self = Self::from(0x001e);
    /// 一级数据缓存无需填充的分配。
    pub const L1D_CACHE_ALLOCATE: Self = Self::from(0x001f);
    /// 二级数据缓存无需填充的分配。
    pub const L2D_CACHE_ALLOCATE: Self = Self::from(0x0020);
    /// 已退休的分支指令。
    pub const BR_RETIRED: Self = Self::from(0x0021);
    /// 已退休且预测失败的分支。
    pub const BR_MIS_PRED_RETIRED: Self = Self::from(0x0022);
    /// 前端原因造成的发射停顿周期。
    pub const STALL_FRONTEND: Self = Self::from(0x0023);
    /// 后端原因造成的发射停顿周期。
    pub const STALL_BACKEND: Self = Self::from(0x0024);
    /// 一级数据 TLB 访问。
    pub const L1D_TLB: Self = Self::from(0x0025);
    /// 一级指令 TLB 访问。
    pub const L1I_TLB: Self = Self::from(0x0026);
    /// 二级指令缓存访问。
    pub const L2I_CACHE: Self = Self::from(0x0027);
    /// 二级指令缓存填充。
    pub const L2I_CACHE_REFILL: Self = Self::from(0x0028);
    /// 三级数据缓存无需填充的分配。
    pub const L3D_CACHE_ALLOCATE: Self = Self::from(0x0029);
    /// 三级数据缓存填充。
    pub const L3D_CACHE_REFILL: Self = Self::from(0x002a);
    /// 三级数据缓存访问。
    pub const L3D_CACHE: Self = Self::from(0x002b);
    /// 三级数据缓存写回。
    pub const L3D_CACHE_WB: Self = Self::from(0x002c);
    /// 二级数据 TLB 填充。
    pub const L2D_TLB_REFILL: Self = Self::from(0x002d);
    /// 二级指令 TLB 填充。
    pub const L2I_TLB_REFILL: Self = Self::from(0x002e);
    /// 二级数据 TLB 访问。
    pub const L2D_TLB: Self = Self::from(0x002f);
    /// 二级指令 TLB 访问。
    pub const L2I_TLB: Self = Self::from(0x0030);
    /// 访问另一处理器插槽。
    pub const REMOTE_ACCESS: Self = Self::from(0x0031);
    /// 末级缓存访问。
    pub const LL_CACHE: Self = Self::from(0x0032);
    /// 末级缓存未命中。
    pub const LL_CACHE_MISS: Self = Self::from(0x0033);
    /// 触发页表遍历的数据 TLB 访问。
    pub const DTLB_WALK: Self = Self::from(0x0034);
    /// 触发页表遍历的指令 TLB 访问。
    pub const ITLB_WALK: Self = Self::from(0x0035);
    /// 末级缓存读访问。
    pub const LL_CACHE_RD: Self = Self::from(0x0036);
    /// 末级缓存读未命中。
    pub const LL_CACHE_MISS_RD: Self = Self::from(0x0037);
    /// 读取另一处理器插槽的内存。
    pub const REMOTE_ACCESS_RD: Self = Self::from(0x0038);
    /// 一级数据缓存长延迟读未命中。
    pub const L1D_CACHE_LMISS_RD: Self = Self::from(0x0039);
    /// 已退休的微操作。
    pub const OP_RETIRED: Self = Self::from(0x003a);
    /// 推测执行的微操作。
    pub const OP_SPEC: Self = Self::from(0x003b);
    /// 无操作送入执行阶段的周期。
    pub const STALL: Self = Self::from(0x003c);
    /// 因后端停顿而空置的执行槽。
    pub const STALL_SLOT_BACKEND: Self = Self::from(0x003d);
    /// 因前端停顿而空置的执行槽。
    pub const STALL_SLOT_FRONTEND: Self = Self::from(0x003e);
    /// 空置的执行槽。
    pub const STALL_SLOT: Self = Self::from(0x003f);

    // PMCEID 扩展事件。
    /// 统计剖析的采样总体。
    pub const SAMPLE_POP: Self = Self::from(0x4000);
    /// 统计剖析取得的样本。
    pub const SAMPLE_FEED: Self = Self::from(0x4001);
    /// 通过过滤的统计剖析样本。
    pub const SAMPLE_FILTRATE: Self = Self::from(0x4002);
    /// 与此前样本冲突的统计剖析样本。
    pub const SAMPLE_COLLISION: Self = Self::from(0x4003);
    /// 固定频率周期。
    pub const CNT_CYCLES: Self = Self::from(0x4004);
    /// 访存导致的后端停顿周期。
    pub const STALL_BACKEND_MEM: Self = Self::from(0x4005);
    /// 一级指令缓存长延迟未命中。
    pub const L1I_CACHE_LMISS: Self = Self::from(0x4006);
    /// 二级数据缓存长延迟读未命中。
    pub const L2D_CACHE_LMISS_RD: Self = Self::from(0x4009);
    /// 二级指令缓存长延迟未命中。
    pub const L2I_CACHE_LMISS: Self = Self::from(0x400a);
    /// 三级数据缓存长延迟读未命中。
    pub const L3D_CACHE_LMISS_RD: Self = Self::from(0x400b);
    /// 跟踪缓冲区写指针回绕。
    pub const TRB_WRAP: Self = Self::from(0x400c);
    /// 跟踪缓冲区触发事件。
    pub const TRB_TRIG: Self = Self::from(0x400e);
    /// 跟踪单元外部输出 0。
    pub const TRCEXTOUT0: Self = Self::from(0x4010);
    /// 跟踪单元外部输出 1。
    pub const TRCEXTOUT1: Self = Self::from(0x4011);
    /// 跟踪单元外部输出 2。
    pub const TRCEXTOUT2: Self = Self::from(0x4012);
    /// 跟踪单元外部输出 3。
    pub const TRCEXTOUT3: Self = Self::from(0x4013);
    /// 交叉触发接口输出 4。
    pub const CTI_TRIGOUT4: Self = Self::from(0x4018);
    /// 交叉触发接口输出 5。
    pub const CTI_TRIGOUT5: Self = Self::from(0x4019);
    /// 交叉触发接口输出 6。
    pub const CTI_TRIGOUT6: Self = Self::from(0x401a);
    /// 交叉触发接口输出 7。
    pub const CTI_TRIGOUT7: Self = Self::from(0x401b);
    /// 因非对齐而增加延迟的访存。
    pub const LDST_ALIGN_LAT: Self = Self::from(0x4020);
    /// 因非对齐而增加延迟的加载。
    pub const LD_ALIGN_LAT: Self = Self::from(0x4021);
    /// 因非对齐而增加延迟的存储。
    pub const ST_ALIGN_LAT: Self = Self::from(0x4022);
    /// 执行内存标签检查的数据访问。
    pub const MEM_ACCESS_CHECKED: Self = Self::from(0x4024);
    /// 执行内存标签检查的数据读访问。
    pub const MEM_ACCESS_CHECKED_RD: Self = Self::from(0x4025);
    /// 执行内存标签检查的数据写访问。
    pub const MEM_ACCESS_CHECKED_WR: Self = Self::from(0x4026);

    /// 查询本核启动信息中的事件位图。
    ///
    /// `None` 表示编号超出位图范围，支持情况须查询实际 CPU 的手册。
    #[inline]
    pub const fn bitmap_support(self, events: &[u64; 2]) -> Option<bool> {
        match self.value() {
            code @ 0x0000..=0x003f => Some(events[0] & (1 << code) != 0),
            code @ 0x4000..=0x403f => Some(events[1] & (1 << (code - 0x4000)) != 0),
            _ => None,
        }
    }
}

/// 配置性能计数时选择的范围。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PmuScope {
    /// 指定线程的 EL0 执行。
    Thread(Cap<Tcb>),
    /// 本核的 EL0 和 EL1 执行，包括线程切换和内核空闲路径。
    Core,
}

/// 单个事件的累计计数。`Read` 按配置顺序返回。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PmuCount {
    /// 事件编号。
    pub event: PmuEvent,
    /// 从最近一次启动起累计的值，达到 `u64::MAX` 后保持该值。
    pub count: u64,
}

repr_enum! {
    /// [`PmuControl`](crate::PmuControl) 的方法。
    pub enum PmuControlOp: u64, start = 1, step = 1 {
        /// 设置测量范围及事件组，需要控制能力和目标上下文的 Write 权限。
        /// 附带能力 0 为目标上下文。整核计数只带一个能力，
        /// 线程计数另用附带能力 1 指定 TCB。每个线程最多关联一个上下文。
        /// MR0 为事件数，MR1 起为互异的事件编号。
        /// 停止计数后可重新配置。事件数须在 1 至 Retype 分配的容量之间，
        /// 超出此范围返回 `RangeError`。事件组还须满足本核可编程计数器的数量限制。
        /// 事件编号须能写入硬件选择字段，
        /// 拒绝通用事件位图未通告的事件及 `SW_INCR` 和 `CHAIN`。
        /// 对位图范围之外的编号，调用者须确认实际 CPU 支持并解释结果。
        /// 成功后清零计数，失败保留此前的范围、事件与计数。
        /// 本核未启用 PMU 时返回 `IllegalOperation`。
        Configure,
    }
}

repr_enum! {
    /// [`PmuContext`](crate::PmuContext) 的方法。上下文由 `PmuControl` 配置后可用。
    pub enum PmuContextOp: u64, start = 1, step = 1 {
        /// 从零启动整组计数，需要 Write 权限。
        /// 整核计数独占本核 PMU，与任一已启动的线程计数互斥。
        /// 线程模式下，目标 TCB 须仍然存在。
        Start,
        /// 停止计数并保留累计值，需要 Write 权限。重复停止保持原值。
        Stop,
        /// 读取计数，需要 Read 权限。MR0 给出接收容量，成功回复 MR0 为事件数。
        /// IPC buffer 的 msg 中每项占两字，依次为事件编号及累计值。
        /// 容量不足时返回错误，缓冲区保持原状。整核计数在取快照期间短暂停止。
        /// 目标 TCB 被销毁后仍可读取此前累计值。
        Read,
    }
}

impl PmuContextOp {
    /// 一个上下文最多使用 31 个可编程计数器及一个专用周期计数器。
    pub const MAX_COUNTERS: usize = 32;
}
