// SPDX-License-Identifier: Apache-2.0
//! 内核能力的双字表示、类型与权限编码。

use core::mem::{offset_of, size_of};
use core::ptr;

use moa_sizes::Sizes;
use moa_types::repr_enum;
use moa_uapi::{CapRights, PhysAddr};

use crate::arch;
use crate::config::KernelConfig;

macro_rules! kernel_cap_kinds {
    ($($(#[$doc:meta])* $name:ident,)+) => {
        repr_enum! {
            /// 内核能力种类，不作为用户 ABI 编号。
            #[derive(core::marker::ConstParamTy)]
            pub(crate) enum CapabilityKind: u64, start = 1, step = 1 {
                $($name,)+
                /// 等待渐进清理的内部对象。
                Zombie,
                /// 被抢占的 Retype 所占用的物理区间。
                RetypeReservation,
                /// 等待分段取消 IPC 等待者的内部能力。
                IpcCleanup,
            }
        }
    };
}

moa_uapi::object_capabilities!(kernel_cap_kinds);

/// 内核能力，固定为两个机器字。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RawCap {
    /// ```text
    /// +--------------+--------------+--------------+----------------------+
    /// | 63        59 | 58        55 | 54        48 | 47                 0 |
    /// |     kind     |    rights    |    private   |    physical address  |
    /// |    5 bits    |    4 bits    |    7 bits    |       48 bits        |
    /// +--------------+--------------+--------------+----------------------+
    /// ```
    meta: u64,
    /// 由能力类型解释的第二个机器字。
    data: u64,
}

impl RawCap {
    const KIND_SHIFT: u32 = 59;
    const KIND_MASK: u64 = 0x1f << Self::KIND_SHIFT;

    const RIGHTS_SHIFT: u32 = 55;
    const RIGHTS_MASK: u64 = CapRights::ALL.value() << Self::RIGHTS_SHIFT;

    const PRIVATE_SHIFT: u32 = 48;
    const PRIVATE_MASK: u64 = 0x7f << Self::PRIVATE_SHIFT;

    const PHYS_MASK: u64 = (1 << Self::PRIVATE_SHIFT) - 1;

    /// 用于初始化的全零空能力。
    pub(crate) const EMPTY: Self = Self { meta: 0, data: 0 };

    #[inline(always)]
    const fn encode_kind(kind: CapabilityKind) -> u64 {
        (kind.value() << Self::KIND_SHIFT) & Self::KIND_MASK
    }

    #[inline(always)]
    const fn encode_rights(rights: CapRights) -> u64 {
        (rights.value() << Self::RIGHTS_SHIFT) & Self::RIGHTS_MASK
    }

    #[inline(always)]
    const fn encode_private(private: u8) -> u64 {
        ((private as u64) << Self::PRIVATE_SHIFT) & Self::PRIVATE_MASK
    }

    /// 编码能力头部和由类型定义的私有字段。
    ///
    /// # Safety
    /// 物理地址须能用 48 位表示。私有字段、数据与权限须满足类型不变量，
    /// 后备对象须在能力存续期间有效。
    #[inline(always)]
    pub(crate) const unsafe fn new(
        kind: CapabilityKind,
        rights: CapRights,
        private: u8,
        physical: PhysAddr,
        data: u64,
    ) -> Self {
        Self {
            meta: Self::encode_kind(kind)
                | Self::encode_rights(rights)
                | Self::encode_private(private)
                | physical.value(),
            data,
        }
    }

    /// 只编码类型，其余字段填零。
    ///
    /// # Safety
    /// kind 须允许私有字段为零。发布能力前须满足对应类型的授权约束。
    #[inline(always)]
    pub(crate) const unsafe fn new_with_kind(kind: CapabilityKind) -> Self {
        Self { meta: Self::encode_kind(kind), data: 0 }
    }

    /// 编码类型和权限，其余字段填零。
    ///
    /// # Safety
    /// kind 须允许私有字段为零，rights 须符合对应类型的授权约束。
    #[inline(always)]
    pub(crate) const unsafe fn new_with_rights(kind: CapabilityKind, rights: CapRights) -> Self {
        // SAFETY: 该类型允许省略私有字段，能力写入请求的权限后才交付。
        let mut cap = unsafe { Self::new_with_kind(kind) };
        cap.meta |= Self::encode_rights(rights);
        cap
    }

    /// 编码类型、权限和物理地址，私有字段和 `data` 填零。
    ///
    /// # Safety
    /// 地址和权限须符合该类型的不变量，且该类型须允许省略私有字段和 `data`。
    #[inline(always)]
    pub(crate) const unsafe fn new_with_rights_phys(
        kind: CapabilityKind,
        rights: CapRights,
        physical: PhysAddr,
    ) -> Self {
        // SAFETY: 调用方保证地址、权限和两个零字段均有效。
        unsafe { Self::new_with_rights_phys_data(kind, rights, physical, 0) }
    }

    /// 编码类型、物理地址和 `data`，权限和私有字段填零。
    ///
    /// # Safety
    /// 地址和数据须符合该类型的不变量，且该类型须允许省略权限和私有字段。
    #[inline(always)]
    pub(crate) const unsafe fn new_with_phys_data(
        kind: CapabilityKind,
        physical: PhysAddr,
        data: u64,
    ) -> Self {
        // SAFETY: 调用方保证地址、数据和两个零字段均有效。
        unsafe { Self::new_with_rights_phys_data(kind, CapRights::NONE, physical, data) }
    }

    /// 编码类型、权限、物理地址和 `data`，私有字段填零。
    ///
    /// # Safety
    /// kind 须允许 7 位私有字段为零。物理地址须在 48 位以内，
    /// 后备对象、数据和权限须符合该类型的不变量。
    #[inline(always)]
    pub(crate) const unsafe fn new_with_rights_phys_data(
        kind: CapabilityKind,
        rights: CapRights,
        physical: PhysAddr,
        data: u64,
    ) -> Self {
        // SAFETY: 调用方保证类型私有字段和对象生命周期有效。
        unsafe { Self::new(kind, rights, 0, physical, data) }
    }

    /// 更新类型专用的 `data` 字。
    ///
    /// # Safety
    ///
    /// 新数据必须满足该能力种类的不变量，并保持已有映射和派生关系有效。
    #[must_use]
    #[inline(always)]
    pub(crate) const unsafe fn with_data(&self, data: u64) -> Self {
        Self { meta: self.meta, data }
    }

    /// 更新选中的私有位和 `data`。
    ///
    /// # Safety
    /// 更新后的私有字段和数据须保持能力的不变量及派生关系。
    #[must_use]
    #[inline(always)]
    pub(crate) const unsafe fn with_private_data(&self, mask: u8, bits: u8, data: u64) -> Self {
        let meta = (self.meta & !Self::encode_private(mask)) | Self::encode_private(bits & mask);
        Self { meta, data }
    }

    /// 将原权限与掩码取交集。
    #[inline(always)]
    pub(crate) const fn with_masked_rights(&self, mask: CapRights) -> Self {
        Self { meta: self.meta & (!Self::RIGHTS_MASK | Self::encode_rights(mask)), data: self.data }
    }

    /// 读取类型位的编码，供快速路径匹配固定编号。
    #[inline(always)]
    pub(crate) const fn kind_bits(&self) -> u64 {
        self.meta >> Self::KIND_SHIFT
    }

    /// 返回已登记的能力种类。空槽和保留编号返回 `None`。
    #[inline(always)]
    pub(crate) const fn kind(&self) -> Option<CapabilityKind> {
        CapabilityKind::try_from(self.kind_bits())
    }

    #[inline(always)]
    pub(crate) const fn is_kind(&self, kind: CapabilityKind) -> bool {
        self.meta & Self::KIND_MASK == Self::encode_kind(kind)
    }

    #[inline(always)]
    pub(crate) const fn has_kind_flag(&self, kind: CapabilityKind, flag: u8) -> bool {
        let flag = Self::encode_private(flag);
        self.meta & (Self::KIND_MASK | flag) == Self::encode_kind(kind) | flag
    }

    /// 按类型和物理地址比较，忽略权限和私有位。
    #[inline(always)]
    pub(crate) const fn same_object(&self, other: &Self) -> bool {
        (self.meta ^ other.meta) & (Self::KIND_MASK | Self::PHYS_MASK) == 0
    }

    /// 比较两份能力写入槽中的类型位。
    #[inline(always)]
    pub(crate) const fn same_kind(&self, other: &Self) -> bool {
        (self.meta ^ other.meta) & Self::KIND_MASK == 0
    }

    /// 读取该种类解释的权限位。
    #[inline(always)]
    pub(crate) const fn rights(&self) -> CapRights {
        CapRights::from_truncated(self.meta >> Self::RIGHTS_SHIFT)
    }

    /// 读取 `meta` 的 7 位类型私有字段。
    #[inline(always)]
    pub(crate) const fn meta_private(&self) -> u8 {
        ((self.meta & Self::PRIVATE_MASK) >> Self::PRIVATE_SHIFT) as u8
    }

    /// 读取 `meta[47:0]` 中的物理地址。
    #[inline(always)]
    pub(crate) const fn physical_address(&self) -> PhysAddr {
        PhysAddr::from(self.meta & Self::PHYS_MASK)
    }

    /// 还原内核对象指针。解引用前须确认能力对应的对象类型和生命周期。
    #[inline(always)]
    pub(crate) const fn pointer<C: KernelConfig, T>(&self) -> *mut T {
        arch::phys_to_virt_ptr::<C, _>(self.physical_address())
    }

    /// 读取完整的 badge 或其他类型专用数据。
    #[inline(always)]
    pub(crate) const fn data(&self) -> u64 {
        self.data
    }

    /// 清零能力头部，保留 `data` 的原值。
    #[inline(always)]
    pub(crate) const fn clear(&mut self) {
        self.meta = 0;
    }

    /// 空槽的 `meta` 为零。
    #[inline(always)]
    pub(crate) const fn is_empty(&self) -> bool {
        self.meta == 0
    }

    /// 同时匹配能力类型的编码和所需的全部权限位。
    #[inline(always)]
    pub(crate) const fn permits(&self, kind: CapabilityKind, rights: CapRights) -> bool {
        let required = Self::encode_rights(rights);
        self.meta & (Self::KIND_MASK | required) == Self::encode_kind(kind) | required
    }

    /// 端点允许发送消息并建立 Reply 调用链。
    #[inline(always)]
    pub(crate) const fn can_call_endpoint(&self) -> bool {
        self.permits(CapabilityKind::Endpoint, CapRights::WRITE)
            && self.rights().allows_reply_chain()
    }
}

/// 由编译期种类限定的内核能力，与槽中的原始值使用相同布局。
#[repr(transparent)]
#[derive(Debug)]
pub(crate) struct Cap<const KIND: CapabilityKind>(RawCap);

impl<const KIND: CapabilityKind> Cap<KIND> {
    /// 编码类型和权限，其余字段填零。
    ///
    /// # Safety
    /// 此类型须允许省略私有字段，权限须满足该类型的授权约束。
    #[inline(always)]
    pub(crate) const unsafe fn new_with_rights(rights: CapRights) -> Self {
        // SAFETY: 调用方保证此类型允许零字段，并提供有效权限。
        Self(unsafe { RawCap::new_with_rights(KIND, rights) })
    }

    /// 编码已按该类型校验的私有字段和公共权限。
    ///
    /// # Safety
    /// 地址须能用 48 位表示，私有字段、数据和权限须符合该类型的不变量。
    #[inline(always)]
    pub(crate) const unsafe fn new(
        rights: CapRights,
        private: u8,
        physical: PhysAddr,
        data: u64,
    ) -> Self {
        // SAFETY: 调用方保证这些字段满足具体能力种类的约束。
        Self(unsafe { RawCap::new(KIND, rights, private, physical, data) })
    }

    /// 编码权限和物理地址，私有字段和 `data` 填零。
    ///
    /// # Safety
    /// 地址和权限须符合该类型的不变量，且该类型须允许省略私有字段和 `data`。
    #[inline(always)]
    pub(crate) const unsafe fn new_with_rights_phys(rights: CapRights, physical: PhysAddr) -> Self {
        // SAFETY: 调用方保证地址、权限和两个零字段均有效。
        Self(unsafe { RawCap::new_with_rights_phys(KIND, rights, physical) })
    }

    /// 类型匹配时借用槽内能力。
    #[inline(always)]
    pub(crate) const fn checked_from(raw: &RawCap) -> Option<&Self> {
        if raw.is_kind(KIND) {
            // SAFETY: 位比较已确认类型，借用沿用原始能力的生命周期。
            Some(unsafe { Self::unchecked_from(raw) })
        } else {
            None
        }
    }

    /// 借用已经确认类型的槽内能力。
    ///
    /// # Safety
    /// 原始能力的类型编号须等于 `KIND`。
    #[inline(always)]
    pub(crate) const unsafe fn unchecked_from(raw: &RawCap) -> &Self {
        // SAFETY: 透明表示与 RawCap 的大小、对齐和字段有效值一致。
        unsafe { &*ptr::from_ref(raw).cast::<Self>() }
    }

    #[inline(always)]
    pub(crate) const fn as_raw(&self) -> &RawCap {
        &self.0
    }

    #[inline(always)]
    pub(crate) const fn into_raw(self) -> RawCap {
        self.0
    }

    #[inline(always)]
    pub(crate) const fn meta_private(&self) -> u8 {
        self.0.meta_private()
    }

    #[inline(always)]
    pub(crate) const fn rights(&self) -> CapRights {
        self.0.rights()
    }
}

const _: () = {
    assert!(CapabilityKind::IpcCleanup.value() <= RawCap::KIND_MASK >> RawCap::KIND_SHIFT);
    assert!(size_of::<RawCap>() == usize::SZ_16);
    assert!(offset_of!(RawCap, meta) == 0);
    assert!(offset_of!(RawCap, data) == usize::SZ_8);
    assert!(size_of::<Cap<{ CapabilityKind::Frame }>>() == usize::SZ_16);
};

#[cfg(test)]
mod tests {
    use core::ptr;

    use moa_sizes::Sizes;
    use moa_uapi::{CapRights, PhysAddr};

    use super::{Cap, CapabilityKind, RawCap};
    use crate::object::{IpiSignalCap, IrqHandlerCap};

    #[test]
    fn capability_tags_start_at_one_and_empty_has_no_kind() {
        assert_eq!(CapabilityKind::Untyped.value(), 1);
        assert_eq!(CapabilityKind::Tcb.value(), 3);
        assert_eq!(CapabilityKind::Zombie.value(), 21);
        assert_eq!(RawCap::EMPTY.kind(), None);
        assert!(RawCap::EMPTY.is_empty());
        for meta in [1, RawCap::KIND_MASK] {
            let invalid = RawCap { meta, data: 0 };
            assert_eq!(invalid.kind(), None);
            assert!(!invalid.is_empty());
        }
    }

    #[test]
    fn configuration_preserves_kind_address_data_and_rights() {
        let physical = PhysAddr::from(u64::SZ_4K);
        // SAFETY: 本测试只检查位编码，不发布能力或解引用模拟地址。
        let (unconfigured, configured) = unsafe {
            (
                IpiSignalCap::new_unconfigured(physical),
                IpiSignalCap::new_configured(physical, 1 << 16, false),
            )
        };
        assert!(configured.as_raw().same_kind(unconfigured.as_raw()));
        assert!(IpiSignalCap::try_from_configured(unconfigured.as_raw()).is_none());
        assert!(IrqHandlerCap::try_from_configured(configured.as_raw()).is_none());
        assert_eq!(configured.as_raw().physical_address(), physical);
        assert_eq!(configured.as_raw().data(), 1 << 16);
        assert_eq!(unconfigured.rights(), CapRights::NONE);
        assert_eq!(configured.rights(), CapRights::NONE);
        let meta = configured.as_raw().meta;
        assert_eq!(meta >> 59, CapabilityKind::IpiSignal.value());
        assert_eq!((meta >> 55) & 0xf, 0);
        assert_eq!((meta >> 48) & 0x7f, 1 << 6);
        let restricted = configured.as_raw().with_masked_rights(CapRights::NONE);
        assert!(IpiSignalCap::try_from_configured(&restricted).is_some());
    }

    #[test]
    fn typed_encoding_reserves_the_header_and_borrows_the_original_storage() {
        type Control = Cap<{ CapabilityKind::AsidControl }>;
        type Frame = Cap<{ CapabilityKind::Frame }>;

        let reserved = CapRights::from(!CapRights::ALL.value());
        // SAFETY: ASID 控制能力只使用公共字段，测试期间不发布能力。
        let raw = unsafe { Control::new(reserved, 0x80, PhysAddr::from(0), 0) }.into_raw();
        // SAFETY: ASID 控制能力不需要私有字段，测试不会发布该能力。
        assert_eq!(raw, unsafe { RawCap::new_with_kind(CapabilityKind::AsidControl) });
        assert_eq!(raw.kind(), Some(CapabilityKind::AsidControl));
        assert_eq!(raw.rights(), CapRights::NONE);
        assert!(Frame::checked_from(&raw).is_none());
        let control = Control::checked_from(&raw).unwrap();
        assert_eq!(control.meta_private(), 0);
        assert_eq!(ptr::from_ref(control).cast::<RawCap>(), ptr::from_ref(&raw));

        let requested = reserved.union(CapRights::WRITE);
        // SAFETY: 只检查编码，测试期间不发布能力。
        let cap = unsafe { RawCap::new_with_rights(CapabilityKind::AsidControl, requested) };
        assert!(cap.permits(CapabilityKind::AsidControl, requested));
        assert_eq!(cap.rights(), CapRights::WRITE);
        assert_eq!(cap.with_masked_rights(reserved), raw);
    }
}
