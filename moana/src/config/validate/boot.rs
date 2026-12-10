// SPDX-License-Identifier: Apache-2.0
//! 静态板型校验与本核启动校验入口。

use moa_boot::{BootInfo, counter_frequency, validate_boot_config, validate_counter_frequency};

use super::{cpu, irq, psci};
use crate::arch;
use crate::config::KernelConfig;

/// 由 `#[moana::runtime]` 在绑定板型时校验内核静态配置。
#[doc(hidden)]
pub const fn __validate<C: KernelConfig>() {
    if let Some(state) = C::SUSPEND.light.as_ref() {
        assert!(!state.quiesce_gic && !state.save_distributor);
    }
    validate_boot_config::<C>();
    assert!(matches!(C::TIMER_INTID, 16..=31), "TIMER_INTID must be a GIC PPI (16..=31)");
}

/// 按启动顺序校验本核的硬件、固件和启动配置。失败时上报状态并停机。
#[moa_sec_macros::init]
pub(crate) fn check_kernel_config<C: KernelConfig>(bootinfo: &BootInfo, spis: &[u16]) {
    let fail = |status| -> ! {
        bootinfo.report_kernel_status(status);
        arch::__halt()
    };
    if let Err(status) = validate_counter_frequency::<C>(counter_frequency()) {
        fail(status);
    }
    if let Err(status) = psci::check::<C>() {
        fail(status);
    }
    if let Err(status) = cpu::check::<C>() {
        fail(status);
    }
    if let Err(status) = BootInfo::validate_domain_count(bootinfo.domain_count) {
        fail(status);
    }
    if let Err(status) = irq::check::<C>(bootinfo, spis) {
        fail(status);
    }
}
