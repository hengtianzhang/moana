// SPDX-License-Identifier: Apache-2.0
//! 物理页能力及其私有字段的编码。

use moa_uapi::{CapRights, PhysAddr};

use super::Mapping;
use crate::kernel::{Cap, CapAddress, CapabilityKind, RawCap};

/// 指向一个物理页或块的能力。
pub(crate) type FrameCap = Cap<{ CapabilityKind::Frame.value() }>;

impl FrameCap {
    const SIZE_SHIFT: u32 = 48;
    const SIZE_MASK: u64 = 0x3f << Self::SIZE_SHIFT;
    const DEVICE_BIT: u64 = 1 << 54;

    /// 创建物理页能力。
    ///
    /// # Safety
    /// 页范围、大小、设备标志和已有映射须由启动或 `Retype` 校验。
    pub(crate) const unsafe fn new_frame(
        physical: PhysAddr,
        mapping: Mapping,
        rights: CapRights,
        size_bits: u8,
        device: bool,
    ) -> Self {
        let payload = CapAddress::phys_to_payload(physical)
            | ((size_bits as u64) << Self::SIZE_SHIFT & Self::SIZE_MASK)
            | if device { Self::DEVICE_BIT } else { 0 };
        // SAFETY: 调用者保证物理页和映射有效，构造器统一写入类型和权限。
        unsafe { Self::encode(mapping.value(), payload, rights) }
    }

    pub(crate) const fn physical(&self) -> u64 {
        CapAddress::value(self.as_raw())
    }

    pub(super) const fn size_bits(&self) -> u64 {
        (self.meta_payload() & Self::SIZE_MASK) >> Self::SIZE_SHIFT
    }

    pub(crate) const fn is_device(&self) -> bool {
        self.meta_payload() & Self::DEVICE_BIT != 0
    }

    pub(super) const fn mapping(&self) -> Mapping {
        self.as_raw().mapping()
    }

    /// 生成更新过映射记录的槽内编码。
    ///
    /// # Safety
    /// 映射记录须和页表操作保持一致。
    pub(super) const unsafe fn with_mapping(&self, mapping: Mapping) -> RawCap {
        // SAFETY: 调用者保证映射记录和页表一致。
        unsafe { self.as_raw().with_mapping(mapping) }
    }
}
