//! 内核镜像的编译期配置。

use moa_boot::{BootConfig, IrqchipConfig};
use moa_time::Tick;

/// 由板型固件描述的 PSCI 空闲状态。退出时延使用系统计数器 tick。
#[derive(Clone, Copy, Debug)]
pub struct SuspendState {
    /// 固件接受的 `CPU_SUSPEND` 的 `power_state` 编码。
    pub parameter: u32,
    /// 从唤醒事件到内核可继续执行的最坏时延。
    pub exit_ticks: Tick,
    /// 此状态下本核虚拟定时器能否触发唤醒。
    pub timer_wakes: bool,
    /// 入睡时须由内核静止本核 GIC 接口，唤醒后恢复。
    pub quiesce_gic: bool,
    /// 平台将丢失共享分发器状态，由进入深睡的核负责恢复。
    pub save_distributor: bool,
}

/// 一份内核镜像的编译期配置。
///
/// 内核二进制程序按核心组实现此 trait，通用配置来自 `moatargets` 的构建计划。
/// 固件睡眠状态由板型按其支持的深度提供。
pub trait KernelConfig: BootConfig {
    /// 本核的 standby 参数，由板型按实际唤醒能力选择。
    const LIGHT_SLEEP: Option<SuspendState> = None;

    /// 最后一个在线核使用的 powerdown 参数，要求保留内核及用户 RAM。
    const DEEP_SLEEP: Option<SuspendState> = None;

    /// `EL1` 虚拟定时器（`CNTV`）的 `GIC` PPI INTID，范围为 16 至 31。
    /// 由内核二进制程序按板型填写。
    const TIMER_INTID: u16;

    /// 由内核二进制程序按板型填写的中断控制器类型和寄存器布局。
    /// 选择 `GICv3` 时须启用 `CPU_CAP.has_gicv3`，
    /// 并使用与加载器相同的逐核重分发器区间表。
    const IRQCHIP: IrqchipConfig;
}
