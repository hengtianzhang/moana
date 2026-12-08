// SPDX-License-Identifier: Apache-2.0
//! 编码 `GICv3` 的核间中断目标。

pub(crate) const SGI_TARGET_LIST: u64 = u16::MAX as u64;

/// 编码一个核的 Aff3、Aff2、Aff1、RS 和核在目标列表中的位。
pub(crate) const fn sgi_target(affinity: u64) -> u64 {
    ((affinity >> 32) & 255) << 48
        | ((affinity >> 16) & 255) << 32
        | ((affinity >> 8) & 255) << 16
        | ((affinity & 255) >> 4) << 44
        | 1 << (affinity & 15)
}
