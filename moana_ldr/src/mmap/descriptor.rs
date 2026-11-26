//! 加载器与内核临时页表共用的描述符和内存属性。

pub(crate) const DESC_TABLE: u64 = 0b11;

const DESC_BLOCK: u64 = 0b01;
const DESC_INNER_SHAREABLE: u64 = 0b11 << 8;
const DESC_AF: u64 = 1 << 10;
pub(super) const DESC_CONT: u64 = 1 << 52;
const DESC_PXN: u64 = 1 << 53;
const DESC_UXN: u64 = 1 << 54;

const MAIR_DEVICE_NGNRE_INDEX: u64 = 1;
const MAIR_NORMAL_INDEX: u64 = 4;

/// `Attr1` 为 `Device-nGnRE`，`Attr4` 为内外层 WBWA 的 Normal 内存。
pub(crate) const MAIR_ATTR: u64 =
    (0x04 << (MAIR_DEVICE_NGNRE_INDEX * 8)) | (0xff << (MAIR_NORMAL_INDEX * 8));

/// 启动期 Normal 内存块的描述符属性，使用 `MAIR_EL1.Attr4`。
pub(crate) const BOOT_MM_NORMALFLAGS: u64 =
    DESC_BLOCK | DESC_INNER_SHAREABLE | DESC_AF | (MAIR_NORMAL_INDEX << 2);
/// 启动期 Device 内存块的描述符属性，使用 `MAIR_EL1.Attr1` 的 `Device-nGnRE`。
pub(crate) const BOOT_MM_DEVICEFLAGS: u64 = DESC_BLOCK
    | DESC_INNER_SHAREABLE
    | DESC_AF
    | (MAIR_DEVICE_NGNRE_INDEX << 2)
    | DESC_PXN
    | DESC_UXN;
