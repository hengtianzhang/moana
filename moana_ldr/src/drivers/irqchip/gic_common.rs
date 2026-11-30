//! `GICv2` 和 `GICv3` 共用的中断编号边界。

/// 首个共享外设中断（SPI）的 INTID。
pub(crate) const FIRST_SPI: usize = 32;

/// 常规 INTID 的排他上界，1020 至 1023 为特殊编号。
pub(crate) const MAX_GIC_IRQS: usize = 1020;
