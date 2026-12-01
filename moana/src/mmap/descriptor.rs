// SPDX-License-Identifier: Apache-2.0
//! 内核 `AArch64` 阶段一地址翻译的页表描述符。

use moa_boot::{
    DESC_AF, DESC_BLOCK, DESC_DEVICE_NGNRE, DESC_INNER_SHAREABLE, DESC_NORMAL, DESC_PXN, DESC_UXN,
};

/// EL1 可读、可写、可执行的内核镜像块。
pub(super) const KERNEL_BLOCK: u64 =
    DESC_BLOCK | DESC_AF | DESC_INNER_SHAREABLE | DESC_NORMAL | DESC_UXN;
/// EL1 可读写的 RAM 线性映射块。
pub(super) const RAM_BLOCK: u64 = KERNEL_BLOCK | DESC_PXN;
/// EL1 可读写的设备块。
pub(super) const DEVICE_BLOCK: u64 = DESC_BLOCK | DESC_AF | DESC_DEVICE_NGNRE | DESC_PXN | DESC_UXN;
