//! 内核镜像的编译期配置。

use moa_boot::BootConfig;
use moa_time::Tick;

/// PSCI 挂起方式。
#[derive(Clone, Copy, Debug)]
pub enum SuspendMethod {
    /// 使用指定的 `power_state` 调用 `CPU_SUSPEND`。
    Cpu(u32),
    /// 调用 `SYSTEM_SUSPEND`，仅用于深睡。
    System,
}

/// 由板型固件描述的 PSCI 空闲状态。退出时延使用系统计数器 tick。
#[derive(Clone, Copy, Debug)]
pub struct SuspendState {
    /// 固件挂起方式。
    pub method: SuspendMethod,
    /// 从唤醒事件到内核可继续执行的最坏时延。
    pub exit_ticks: Tick,
    /// 此状态下本核虚拟定时器能否触发唤醒。
    pub timer_wakes: bool,
    /// 入睡时须由内核静止本核 GIC 接口，唤醒后恢复。
    pub quiesce_gic: bool,
    /// 平台将丢失共享分发器状态，由进入深睡的核负责恢复。
    /// SPI 路由、优先级、分组和触发方式沿用加载器配置。
    pub save_distributor: bool,
}

/// 板型支持的 PSCI 休眠状态。
#[derive(Debug)]
pub struct SuspendConfig {
    /// 本核的 standby 状态，固件直接返回并保留本核虚拟定时器寄存器。
    pub light: Option<SuspendState>,
    /// 最后一个在线核使用的 powerdown 状态，要求保留内核、用户和中断表 RAM。
    /// 固件须保留 ITS 完整现场，或以复位状态交还 ITS。
    pub deep: Option<SuspendState>,
}

impl SuspendConfig {
    /// 板型未提供浅睡和深睡状态。
    pub const NONE: Self = Self { light: None, deep: None };
}

/// 一份内核镜像的编译期配置。
///
/// 内核二进制程序按核心组实现此 trait，通用配置来自 `moatargets` 的构建计划。
/// 固件睡眠状态由板型按其支持的深度提供。
/// 掉电时，固件须保留 LPI 待处理状态或在复位前同步到表 RAM。
pub trait KernelConfig: BootConfig {
    /// 板型提供的休眠配置。
    const SUSPEND: SuspendConfig = SuspendConfig::NONE;

    /// `EL1` 虚拟定时器（`CNTV`）的 `GIC` PPI INTID，范围为 16 至 31。
    /// 由内核二进制程序按板型填写。
    const TIMER_INTID: u16;

    /// 板型的 PMU 溢出中断 GIC PPI INTID。内核在启用 `PMUv3` 时使用。
    const PMU_INTID: u16;
}
