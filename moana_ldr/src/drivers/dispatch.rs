// SPDX-License-Identifier: Apache-2.0
//! 汇集加载器驱动使用的物理寄存器区间。

use moa_boot::const_mmio_table;
use moa_uapi::PhysRange;

use super::{irqchip, serial};
use crate::config::LoaderConfig;

/// 返回板型所选串口和中断控制器的全部物理寄存器区间。
pub(crate) const fn devices_ranges<C: LoaderConfig>() -> &'static [PhysRange] {
    const { const_mmio_table(&[serial::mmio_ranges::<C>(), irqchip::mmio_ranges::<C>()]) }
}
