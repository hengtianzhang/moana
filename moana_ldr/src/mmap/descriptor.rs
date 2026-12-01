//! 加载器启动映射使用的块属性。

use moa_boot::{
    DESC_AF, DESC_BLOCK, DESC_DEVICE_NGNRE, DESC_INNER_SHAREABLE, DESC_NORMAL, DESC_PXN, DESC_UXN,
};

pub(super) const DESC_CONT: u64 = 1 << 52;

/// 启动期 Normal 内存块的描述符属性，使用 `MAIR_EL1.Attr4`。
pub(crate) const BOOT_MM_NORMALFLAGS: u64 =
    DESC_BLOCK | DESC_INNER_SHAREABLE | DESC_AF | DESC_NORMAL;
/// 启动期 Device 内存块的描述符属性，使用 `MAIR_EL1.Attr1` 的 `Device-nGnRE`。
pub(crate) const BOOT_MM_DEVICEFLAGS: u64 =
    DESC_BLOCK | DESC_INNER_SHAREABLE | DESC_AF | DESC_DEVICE_NGNRE | DESC_PXN | DESC_UXN;
