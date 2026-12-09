// SPDX-License-Identifier: Apache-2.0
//! `AArch64` 阶段一页表描述符的公共字段，以及加载器交给内核的 MAIR 槽位布局。

/// 直接映射物理块的描述符类型。
pub const DESC_BLOCK: u64 = 0b01;
/// 指向下一级页表的描述符类型。
pub const DESC_TABLE: u64 = 0b11;
/// 描述符类型字段，最低位同时表示有效。
pub const DESC_TYPE_MASK: u64 = 0b11;
/// 描述符有效位。
pub const DESC_VALID: u64 = 1;

/// 块描述符的 Inner Shareable 属性。
pub const DESC_INNER_SHAREABLE: u64 = 0b11 << 8;
/// 块描述符的访问标志。
pub const DESC_AF: u64 = 1 << 10;
/// 标记一组满足连续映射约束的块或页描述符。
pub const DESC_CONT: u64 = 1 << 52;
/// 禁止 EL1 执行。
pub const DESC_PXN: u64 = 1 << 53;
/// 禁止 EL0 执行。
pub const DESC_UXN: u64 = 1 << 54;

const MAIR_DEVICE_NGNRE_INDEX: u64 = 1;
const MAIR_NORMAL_NC_INDEX: u64 = 2;
const MAIR_NORMAL_INDEX: u64 = 4;

/// 描述符中选择 Device-nGnRE 的 `AttrIndx` 字段。
pub const DESC_DEVICE_NGNRE: u64 = MAIR_DEVICE_NGNRE_INDEX << 2;
/// 普通不可缓存内存的 MAIR 属性槽。
pub const DESC_NORMAL_NC: u64 = MAIR_NORMAL_NC_INDEX << 2;
/// 描述符中选择内外层 WBWA Normal 内存的 `AttrIndx` 字段。
pub const DESC_NORMAL: u64 = MAIR_NORMAL_INDEX << 2;

/// 加载器写入 `MAIR_EL1` 的值，内核沿用相同的内存属性槽位。
pub const MAIR_ATTR: u64 = (0x04 << (MAIR_DEVICE_NGNRE_INDEX * 8))
    | (0x44 << (MAIR_NORMAL_NC_INDEX * 8))
    | (0xff << (MAIR_NORMAL_INDEX * 8));
