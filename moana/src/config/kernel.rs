//! Build-time configuration of the kernel image.

use moa_boot::BootConfig;
use moa_time::Tick;

/// Firmware idle state with exit latency in system counter ticks.
#[derive(Clone, Copy, Debug)]
pub struct SuspendState {
    /// Firmware's `power_state` argument for `CPU_SUSPEND`.
    pub parameter: u32,
    /// Worst-case delay from wake-up event to when the kernel can continue execution.
    pub exit_ticks: Tick,
    /// Whether this core's virtual timer can wake it from this state.
    pub timer_wakes: bool,
    /// The kernel must quiesce the local GIC interface on sleep and restore it on wakeup.
    pub quiesce_gic: bool,
    /// The platform will lose shared distributor state, to be restored by the core entering deep
    /// sleep.
    /// SPI routing, priority, grouping, and triggering mechanisms inherit the loader configuration.
    pub save_distributor: bool,
}

/// PSCI suspend states supported by the board.
#[derive(Debug)]
pub struct SuspendConfig {
    /// Standby state for this core. Firmware returns directly, preserving the
    /// core's virtual timer registers.
    pub light: Option<SuspendState>,
    /// The powerdown state for the last online core must retain RAM for the kernel, user space and
    /// interrupt tables.
    /// Firmware must preserve the complete ITS context, or return ITS to reset state.
    pub deep: Option<SuspendState>,
}

impl SuspendConfig {
    /// Disable both light and deep sleep.
    pub const NONE: Self = Self { light: None, deep: None };
}

/// Build-time configuration for a kernel image.
///
/// The kernel binary implements this trait by core group, with generic configuration from the
/// `moatargets` build plan. Firmware sleep states are provided by board type based on its supported
/// depth. On power loss, firmware must retain LPI pending state or synchronize it to
/// table RAM prior to reset.
pub trait KernelConfig: BootConfig {
    /// Suspend states available on this board.
    const SUSPEND: SuspendConfig = SuspendConfig::NONE;

    /// The GIC PPI INTID for EL1 virtual timer (`CNTV`), ranging from 16 to 31. Filled by the
    /// kernel binary according to board type.
    const TIMER_INTID: u16;

    /// GIC PPI INTID for PMU overflow interrupts when `PMUv3` is enabled.
    const PMU_INTID: u16;
}
