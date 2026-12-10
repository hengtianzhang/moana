// SPDX-License-Identifier: Apache-2.0
//! 静态板型校验与本核启动校验入口。

use moa_boot::{BootInfo, KernelBootStatus, validate_boot_config, validate_counter_frequency};

use super::{cpu, psci};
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

/// 核对本核的硬件、固件和启动配置，向加载器报告首个错误并停机。
#[moa_sec_macros::init]
pub(crate) fn check_kernel_config<C: KernelConfig>(bootinfo: &BootInfo) {
    let status = if validate_counter_frequency::<C>().is_err() {
        KernelBootStatus::COUNTER_FREQUENCY_MISMATCH
    } else if let Err(status) = psci::check::<C>() {
        status
    } else if !cpu::check::<C>() {
        KernelBootStatus::CPU_CAP_MISMATCH
    } else if !(1..=BootInfo::MAX_DOMAINS).contains(&bootinfo.domain_count) {
        KernelBootStatus::INVALID_DOMAIN_COUNT
    } else {
        return;
    };
    bootinfo.report_kernel_status(status);
    arch::__halt();
}
