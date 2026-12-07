// SPDX-License-Identifier: Apache-2.0
//! 内核能力的双字表示、类型与权限编码。

use core::mem::{offset_of, size_of};
use core::ptr;

use moa_sizes::Sizes;
use moa_types::repr_enum;
use moa_uapi::{CapRights, PhysAddr};

use crate::arch;

macro_rules! kernel_cap_kinds {
    ($($(#[$doc:meta])* $name:ident,)+) => {
        repr_enum! {
            /// 内核能力种类，不作为用户 ABI 编号。
            pub(crate) enum CapabilityKind: u64, start = 1, step = 1 {
                $($name,)+
                /// 等待渐进清理的内部对象。
                Zombie,
            }
        }
    };
}

moa_uapi::object_capabilities!(kernel_cap_kinds);

/// 内核能力，固定为两个机器字。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RawCap {
    /// 能力头部与类型私有字段。
    ///
    /// ```text
    /// +--------------+--------------+------------------------+
    /// | 63        59 | 58        55 | 54                   0 |
    /// |     kind     |    rights    |         payload        |
    /// |    5 bits    |    4 bits    |         55 bits        |
    /// +--------------+--------------+------------------------+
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

    const HEADER_MASK: u64 = Self::KIND_MASK | Self::RIGHTS_MASK;

    /// 用于初始化的全零空能力。
    pub(crate) const EMPTY: Self = Self { meta: 0, data: 0 };

    #[inline(always)]
    const fn encode_rights(rights: CapRights) -> u64 {
        rights.intersection(CapRights::ALL).value() << Self::RIGHTS_SHIFT
    }

    /// 编码能力头部和由类型定义的私有字段。
    ///
    /// # Safety
    /// 私有数据与权限须满足 kind 的不变量和对象生命周期约束。
    #[inline(always)]
    pub(crate) const unsafe fn new(
        kind: CapabilityKind,
        rights: CapRights,
        payload: u64,
        data: u64,
    ) -> Self {
        Self {
            meta: (kind.value() << Self::KIND_SHIFT)
                | Self::encode_rights(rights)
                | (payload & !Self::HEADER_MASK),
            data,
        }
    }

    /// 只编码类型，权限和私有字段均为零。
    ///
    /// # Safety
    /// kind 须允许私有字段为零。发布能力前须满足对应类型的授权约束。
    #[inline(always)]
    pub(crate) const unsafe fn new_with_kind(kind: CapabilityKind) -> Self {
        Self { meta: kind.value() << Self::KIND_SHIFT, data: 0 }
    }

    /// 编码类型和权限，两个私有字段均为零。
    ///
    /// # Safety
    /// kind 须允许私有字段为零，rights 须符合对应类型的授权约束。
    #[inline(always)]
    pub(crate) const unsafe fn new_with_rights(kind: CapabilityKind, rights: CapRights) -> Self {
        // SAFETY: 调用方保证私有字段可为零，能力写入请求的权限后才交付。
        let mut cap = unsafe { Self::new_with_kind(kind) };
        cap.meta |= Self::encode_rights(rights);
        cap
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

    #[inline(always)]
    pub(crate) const fn with_rights_mask(&self, rights: CapRights) -> Self {
        Self {
            meta: self.meta & (!Self::RIGHTS_MASK | Self::encode_rights(rights)),
            data: self.data,
        }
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
        self.meta & Self::KIND_MASK == kind.value() << Self::KIND_SHIFT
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

    /// 读取完整的 badge 或其他类型专用数据。
    #[inline(always)]
    pub(crate) const fn data(&self) -> u64 {
        self.data
    }

    /// 读取 `meta` 的类型私有部分。
    #[inline(always)]
    pub(crate) const fn meta_payload(&self) -> u64 {
        self.meta & !Self::HEADER_MASK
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
        let mask = Self::KIND_MASK | required;
        self.meta & mask == (kind.value() << Self::KIND_SHIFT) | required
    }

    /// 端点允许发送消息并建立 Reply 调用链。
    #[inline(always)]
    pub(crate) const fn can_call_endpoint(&self) -> bool {
        self.permits(CapabilityKind::Endpoint, CapRights::WRITE)
            && self.rights().allows_reply_chain()
    }
}

/// 供在私有字段低 48 位编码地址的能力复用。
pub(crate) struct CapAddress;

impl CapAddress {
    const MASK: u64 = (1 << 48) - 1;

    /// 取已校验的 48 位物理地址作为能力字段。
    #[inline(always)]
    pub(crate) const fn phys_to_payload(physical: PhysAddr) -> u64 {
        physical.value()
    }

    /// 将内核 RAM 直映地址转换为能力地址字段。
    #[inline(always)]
    pub(crate) const fn virt_to_payload(address: u64) -> u64 {
        Self::phys_to_payload(arch::virt_to_phys(address))
    }

    /// # Safety
    /// kind 的 `meta` 私有部分须只需地址，数据和权限须符合其不变量。
    /// 地址须指向 RAM 直映区内的存活对象。
    pub(crate) const unsafe fn new_cap_from_virt(
        kind: CapabilityKind,
        address: u64,
        data: u64,
        rights: CapRights,
    ) -> RawCap {
        // SAFETY: 调用方保证类型私有字段和对象生命周期有效。
        unsafe { RawCap::new(kind, rights, Self::virt_to_payload(address), data) }
    }

    /// # Safety
    /// kind 的 `meta` 私有部分须只需地址。物理地址须在 48 位以内，
    /// 后备对象、数据和权限须符合该类型的不变量。
    pub(crate) const unsafe fn new_cap_from_phys(
        kind: CapabilityKind,
        physical: PhysAddr,
        data: u64,
        rights: CapRights,
    ) -> RawCap {
        // SAFETY: 调用方保证类型私有字段和对象生命周期有效。
        unsafe { RawCap::new(kind, rights, Self::phys_to_payload(physical), data) }
    }

    #[inline(always)]
    pub(crate) const fn value(cap: &RawCap) -> u64 {
        cap.meta_payload() & Self::MASK
    }

    /// 还原按此布局编码的内核对象地址。
    #[inline(always)]
    pub(crate) const fn pointer<T>(cap: &RawCap) -> *mut T {
        #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
        {
            (arch::RAM_VIRT_BASE + Self::value(cap)) as *mut T
        }
        #[cfg(not(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat")))]
        {
            let signed = i64::from_ne_bytes((Self::value(cap) << 16).to_ne_bytes());
            (signed >> 16) as *mut T
        }
    }
}

/// 由具体能力指定配置位，位于 `meta` 的类型私有字段中。
pub(crate) trait CapConfiguration {
    const CONFIGURED_BIT: u64;
}

/// 由编译期种类限定的内核能力，与槽中的原始值使用相同布局。
#[repr(transparent)]
#[derive(Debug)]
pub(crate) struct Cap<const KIND: u64>(RawCap);

impl<const KIND: u64> Cap<KIND> {
    const VERIFIED_KIND: CapabilityKind = match CapabilityKind::try_from(KIND) {
        Some(kind) => kind,
        None => panic!("invalid capability kind"),
    };

    /// 编码已按该类型校验的私有字段和公共权限。
    ///
    /// # Safety
    /// 对象地址、数据和权限须满足该类型的对象生命周期及授权约束。
    pub(crate) const unsafe fn encode(data: u64, payload: u64, rights: CapRights) -> Self {
        // SAFETY: 调用方保证这些字段满足具体能力种类的约束。
        Self(unsafe { RawCap::new(Self::VERIFIED_KIND, rights, payload, data) })
    }

    #[inline(always)]
    pub(crate) const fn try_from_raw(raw: &RawCap) -> Option<&Self> {
        if raw.is_kind(Self::VERIFIED_KIND) {
            // SAFETY: 位比较已确认类型，借用沿用原始能力的生命周期。
            Some(unsafe { Self::from_raw_unchecked(raw) })
        } else {
            None
        }
    }

    /// 借用已经确认类型的槽内能力。
    ///
    /// # Safety
    /// 原始能力的类型编号须等于 `KIND`。
    #[inline(always)]
    pub(crate) const unsafe fn from_raw_unchecked(raw: &RawCap) -> &Self {
        // SAFETY: 透明表示与 RawCap 的大小、对齐和字段有效值一致。
        unsafe { &*ptr::from_ref(raw).cast::<Self>() }
    }

    #[inline(always)]
    pub(crate) const fn as_raw(&self) -> &RawCap {
        &self.0
    }

    pub(crate) const fn into_raw(self) -> RawCap {
        self.0
    }

    #[inline(always)]
    pub(crate) const fn meta_payload(&self) -> u64 {
        self.0.meta_payload()
    }

    #[inline(always)]
    pub(crate) const fn rights(&self) -> CapRights {
        self.0.rights()
    }
}

impl<const KIND: u64> Cap<KIND>
where
    Self: CapConfiguration,
{
    /// 从 Retype 分配的后备对象构造未配置能力。
    ///
    /// # Safety
    /// 私有字段须指向对应种类的独占后备对象，初始数据为零且权限为 `ALL`。
    pub(crate) const unsafe fn new_unconfigured(payload: u64) -> Self {
        // SAFETY: 调用方保证初始状态和独占后备对象有效。
        unsafe { Self::encode(0, payload & !Self::CONFIGURED_BIT, CapRights::ALL) }
    }

    /// # Safety
    /// 地址、数据和权限须满足能力的不变量，发布前须完成配置和所需登记。
    pub(crate) const unsafe fn encode_configured(
        data: u64,
        payload: u64,
        rights: CapRights,
    ) -> Self {
        // SAFETY: 调用方保证已配置的字段有效，此处设置该类型的配置位。
        unsafe { Self::encode(data, payload | Self::CONFIGURED_BIT, rights) }
    }

    pub(crate) const fn is_configured(&self) -> bool {
        self.0.meta & Self::CONFIGURED_BIT != 0
    }

    /// 同时检查类型和私有配置位，供调用和快速路径借用。
    #[inline(always)]
    pub(crate) const fn try_from_configured(raw: &RawCap) -> Option<&Self> {
        let mask = RawCap::KIND_MASK | Self::CONFIGURED_BIT;
        let expected = (Self::VERIFIED_KIND.value() << RawCap::KIND_SHIFT) | Self::CONFIGURED_BIT;
        if raw.meta & mask == expected {
            // SAFETY: 位比较已确认类型和配置状态，借用沿用原始能力的生命周期。
            Some(unsafe { Self::from_raw_unchecked(raw) })
        } else {
            None
        }
    }
}

const _: () = {
    assert!(CapabilityKind::Zombie.value() <= RawCap::KIND_MASK >> RawCap::KIND_SHIFT);
    assert!(size_of::<RawCap>() == usize::SZ_16);
    assert!(offset_of!(RawCap, meta) == 0);
    assert!(offset_of!(RawCap, data) == usize::SZ_8);
    assert!(size_of::<Cap<{ CapabilityKind::Frame.value() }>>() == usize::SZ_16);
};

#[cfg(test)]
mod tests {
    use core::ptr;

    use moa_sizes::Sizes;
    use moa_uapi::CapRights;

    use super::{Cap, CapAddress, CapabilityKind, RawCap};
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
        let address = u64::SZ_4K;
        // SAFETY: 本测试只检查位编码，不发布能力或解引用模拟地址。
        let (unconfigured, configured) = unsafe {
            (
                IpiSignalCap::new_unconfigured(address),
                IpiSignalCap::encode_configured(0, address, CapRights::WRITE),
            )
        };
        assert!(configured.as_raw().same_kind(unconfigured.as_raw()));
        assert!(IpiSignalCap::try_from_configured(unconfigured.as_raw()).is_none());
        assert!(IrqHandlerCap::try_from_configured(configured.as_raw()).is_none());
        assert_eq!(CapAddress::value(configured.as_raw()), address);
        assert_eq!(configured.as_raw().data(), 0);
        assert_eq!(configured.rights(), CapRights::WRITE);
        let meta = configured.as_raw().meta;
        assert_eq!(meta >> 59, CapabilityKind::IpiSignal.value());
        assert_eq!((meta >> 55) & 0xf, CapRights::WRITE.value());
        let restricted = configured.as_raw().with_rights_mask(CapRights::NONE);
        assert!(IpiSignalCap::try_from_configured(&restricted).is_some());
    }

    #[test]
    fn typed_encoding_reserves_the_header_and_borrows_the_original_storage() {
        type Control = Cap<{ CapabilityKind::AsidControl.value() }>;
        type Frame = Cap<{ CapabilityKind::Frame.value() }>;

        let reserved = CapRights::from(!CapRights::ALL.value());
        // SAFETY: ASID 控制能力只使用公共字段，测试期间不发布能力。
        let raw = unsafe { Control::encode(0, RawCap::HEADER_MASK, reserved) }.into_raw();
        // SAFETY: ASID 控制能力不需要私有字段，测试不会发布该能力。
        assert_eq!(raw, unsafe { RawCap::new_with_kind(CapabilityKind::AsidControl) });
        assert_eq!(raw.kind(), Some(CapabilityKind::AsidControl));
        assert_eq!(raw.rights(), CapRights::NONE);
        assert!(Frame::try_from_raw(&raw).is_none());
        let control = Control::try_from_raw(&raw).unwrap();
        assert_eq!(control.meta_payload(), 0);
        assert_eq!(ptr::from_ref(control).cast::<RawCap>(), ptr::from_ref(&raw));

        let requested = reserved.union(CapRights::WRITE);
        // SAFETY: 只检查编码，测试期间不发布能力。
        let cap = unsafe { RawCap::new_with_rights(CapabilityKind::AsidControl, requested) };
        assert!(cap.permits(CapabilityKind::AsidControl, requested));
        assert_eq!(cap.rights(), CapRights::WRITE);
        assert_eq!(cap.with_rights_mask(reserved), raw);
    }
}
