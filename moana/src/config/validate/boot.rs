// SPDX-License-Identifier: Apache-2.0
//! 静态板型校验与本核启动校验入口。

use moa_boot::{BootInfo, FIRST_PPI, FIRST_SPI, validate_boot_config, validate_counter_frequency};
use moa_time::counter_frequency;

use super::{cpu, irq, psci};
use crate::arch;
use crate::config::{KernelConfig, SuspendMethod};
use crate::init::boot_panic;

/// 由 `#[moana::runtime]` 在绑定板型时校验内核静态配置。
#[doc(hidden)]
pub const fn __validate<C: KernelConfig>() {
    if let Some(state) = C::SUSPEND.light.as_ref() {
        assert!(!state.quiesce_gic && !state.save_distributor);
        assert!(matches!(state.method, SuspendMethod::Cpu(_)), "standby requires CPU_SUSPEND");
    }
    validate_boot_config::<C>();
    let timer_intid = C::TIMER_INTID as usize;
    let pmu_intid = C::PMU_INTID as usize;
    assert!(
        timer_intid >= FIRST_PPI && timer_intid < FIRST_SPI,
        "TIMER_INTID must be a GIC PPI (16..=31)"
    );
    assert!(
        pmu_intid >= FIRST_PPI && pmu_intid < FIRST_SPI && pmu_intid != timer_intid,
        "PMU_INTID must be a GIC PPI distinct from the virtual timer"
    );
    let base = C::PHYS_BASE.value();
    let mut mmio = arch::irqchip_mmio_ranges::<C>();
    while let Some((range, remaining)) = mmio.split_first() {
        assert!(
            range.start.value() >= base && range.end.value() <= base + arch::DEVICE_WINDOW_SIZE,
            "GIC MMIO exceeds the kernel Device window"
        );
        mmio = remaining;
    }
}

/// 按启动顺序校验本核的硬件、固件和启动配置。失败时上报状态并停机。
///
/// # Safety
/// 启动块及 SPI 尾表须符合加载器交接协议。
#[moa_sec_macros::init]
pub(crate) unsafe fn check_kernel_config<C: KernelConfig>(bootinfo: &BootInfo) {
    if let Err(status) = validate_counter_frequency::<C>(counter_frequency()) {
        boot_panic(bootinfo, status);
    }
    if let Err(status) = psci::check::<C>() {
        boot_panic(bootinfo, status);
    }
    if let Err(status) = cpu::check::<C>() {
        boot_panic(bootinfo, status);
    }
    if let Err(status) = BootInfo::validate_domain_count(bootinfo.domain_count) {
        boot_panic(bootinfo, status);
    }
    // SAFETY: 调用方保证 SPI 尾表有效。
    if let Err(status) = unsafe { irq::check::<C>(bootinfo) } {
        boot_panic(bootinfo, status);
    }
}
