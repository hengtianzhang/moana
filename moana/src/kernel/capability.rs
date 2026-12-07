// SPDX-License-Identifier: Apache-2.0
//! 内核能力的双字表示、类型与权限编码。

use core::mem::size_of;
use core::ptr;

use moa_sizes::Sizes;
use moa_types::repr_enum;
use moa_uapi::CapRights;

use crate::arch;

repr_enum! {
    /// 内核能力种类，不作为用户 ABI 编号。
    pub(crate) enum CapabilityKind: u64, start = 1, step = 1 {
        /// 未重类型化内存。
        Untyped,
        /// 能力槽表。
        CNode,
        /// 线程。
        Tcb,
        /// 消息端点。
        Endpoint,
        /// 通知。
        Notification,
        /// 回复。
        Reply,
        /// 调度上下文，数据字记录创建时分配的补充记录总数。
        SchedulingContext,
        /// 本核调度控制。
        SchedulingControl,
        /// 域控制。
        DomainControl,
        /// IRQ 控制。
        IrqControl,
        /// IRQ 处理。
        IrqHandler,
        /// SGI 发送。
        IpiSignal,
        /// ASID 控制。
        AsidControl,
        /// ASID 池。
        AsidPool,
        /// 根页表。
        VSpace,
        /// 页表。
        PageTable,
        /// 物理页。
        Frame,
        /// 本核和整机电源管理。
        PowerControl,
        /// 线程的硬件调试上下文。
        DebugContext,
        /// 可绑定线程的浮点和 SIMD 寄存器现场。
        FpContext,
        /// 等待渐进清理的内部对象。
        Zombie,
    }
}

/// 内核能力，固定为两个机器字。
///
/// 第一个字保存按类型定义的数据。第二个字的公共字段是 5 位类型和 4 位权限，
/// 其余位保存对象地址和各类型的私有字段。
/// 内核对象在目标侧通过高地址直映解引用。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RawCap {
    data: u64,
    meta: u64,
}

impl RawCap {
    const ADDRESS_MASK: u64 = (1 << 48) - 1;
    const DEVICE_BIT: u64 = 1 << 63;
    const DIRECT_MAP: u64 = arch::RAM_VIRT_BASE;
    const KIND_MASK: u64 = 0x1f << Self::KIND_SHIFT;
    const KIND_SHIFT: u32 = 48;
    /// 空能力的全零表示。
    pub(crate) const NULL: Self = Self { data: 0, meta: 0 };
    const RIGHTS_SHIFT: u32 = 53;
    const RIGHTS_MASK: u64 = CapRights::ALL.value() << Self::RIGHTS_SHIFT;
    const HEADER_MASK: u64 = Self::KIND_MASK | Self::RIGHTS_MASK;
    const SIZE_SHIFT: u32 = 57;

    /// 创建由内核授予的能力。
    ///
    /// # Safety
    ///
    /// 有后备对象时，地址须指向与 kind 一致的已初始化对象，并在能力销毁前有效。
    /// 对象及其链接只能由同一内核实例访问，不能与其他内核或 Rust 引用并发修改。
    /// `CNode` 使用 `data` 保存 `CapData`，大小为槽数的对数，必须在 1–47 之间；
    /// `guard_size` 与槽索引位数之和不得超过 64。
    /// 其他大小参数、映射信息及权限必须符合相应对象的内核不变量。
    pub(crate) const unsafe fn new(
        kind: CapabilityKind,
        address: u64,
        data: u64,
        rights: CapRights,
        size_bits: u8,
        device: bool,
    ) -> Self {
        let payload = Self::address_payload(address)
            | ((size_bits as u64 & 63) << Self::SIZE_SHIFT)
            | if device { Self::DEVICE_BIT } else { 0 };
        Self::encode(kind, data, payload, rights)
    }

    pub(crate) const fn address_payload(address: u64) -> u64 {
        let address =
            if address >= Self::DIRECT_MAP { address - Self::DIRECT_MAP } else { address };
        address & Self::ADDRESS_MASK
    }

    const fn encode(kind: CapabilityKind, data: u64, payload: u64, rights: CapRights) -> Self {
        Self {
            data,
            meta: (payload & !Self::HEADER_MASK)
                | (kind.value() << Self::KIND_SHIFT)
                | ((rights.value() & CapRights::ALL.value()) << Self::RIGHTS_SHIFT),
        }
    }

    /// 返回已登记的能力种类。空槽和保留编号返回 `None`。
    #[inline(always)]
    pub(crate) const fn kind(&self) -> Option<CapabilityKind> {
        CapabilityKind::try_from(self.kind_bits())
    }

    /// 读取类型位的编码，供快速路径匹配固定编号。
    #[inline(always)]
    pub(crate) const fn kind_bits(&self) -> u64 {
        (self.meta & Self::KIND_MASK) >> Self::KIND_SHIFT
    }

    /// 零类型位表示可供安装能力的空槽。
    #[inline(always)]
    pub(crate) const fn is_empty(&self) -> bool {
        self.meta & Self::KIND_MASK == 0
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

    /// 同时匹配能力类型的编码和所需的全部权限位。
    #[inline(always)]
    pub(crate) const fn permits(&self, kind: CapabilityKind, rights: CapRights) -> bool {
        let required = rights.value() << Self::RIGHTS_SHIFT;
        let mask = Self::KIND_MASK | required;
        self.meta & mask == (kind.value() << Self::KIND_SHIFT) | required
    }

    /// 端点允许发送消息并建立 Reply 调用链。
    #[inline(always)]
    pub(crate) const fn can_call_endpoint(&self) -> bool {
        self.permits(CapabilityKind::Endpoint, CapRights::WRITE) && can_reply(self.rights())
    }

    /// 读取该种类解释的权限位。
    #[inline(always)]
    pub(crate) const fn rights(&self) -> CapRights {
        CapRights::from((self.meta >> Self::RIGHTS_SHIFT) & CapRights::ALL.value())
    }

    pub(crate) const fn with_rights_mask(&self, rights: CapRights) -> Self {
        Self {
            data: self.data,
            meta: self.meta & (!Self::RIGHTS_MASK | (rights.value() << Self::RIGHTS_SHIFT)),
        }
    }

    /// 读取完整的 badge 或其他类型专用数据。
    #[inline(always)]
    pub(crate) const fn data(&self) -> u64 {
        self.data
    }

    /// 读取对象大小参数。
    #[inline(always)]
    pub(crate) const fn size_bits(&self) -> u64 {
        (self.meta >> Self::SIZE_SHIFT) & 63
    }

    /// 返回设备内存标志。
    pub(crate) const fn device(&self) -> bool {
        self.meta & Self::DEVICE_BIT != 0
    }

    /// 返回未作符号扩展的物理地址或对象地址低 48 位。
    pub(crate) const fn address(&self) -> u64 {
        self.meta & Self::ADDRESS_MASK
    }

    /// 还原内核对象地址，目标侧使用高地址直映。
    #[inline(always)]
    pub(crate) const fn pointer<T>(&self) -> *mut T {
        #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
        {
            (Self::DIRECT_MAP + self.address()) as *mut T
        }
        #[cfg(not(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat")))]
        {
            let signed = i64::from_ne_bytes((self.meta << 16).to_ne_bytes());
            (signed >> 16) as *mut T
        }
    }

    /// 更新类型专用数据，不改变地址和权限。
    ///
    /// # Safety
    ///
    /// 新数据必须满足该能力种类的不变量，并保持已有映射和派生关系有效。
    #[must_use]
    pub(crate) const unsafe fn with_data(&self, data: u64) -> Self {
        Self { data, meta: self.meta }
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
        Self(RawCap::encode(Self::VERIFIED_KIND, data, payload, rights))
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
        self.0.meta & !RawCap::HEADER_MASK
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
    /// 地址须指向对应种类的独占后备对象，该类型须允许初始数据为零且权限为 `ALL`。
    pub(crate) const unsafe fn new_unconfigured(address: u64) -> Self {
        // SAFETY: 调用方保证初始状态和独占后备对象有效。
        unsafe { Self::encode(0, RawCap::address_payload(address), CapRights::ALL) }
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
    assert!(size_of::<RawCap>() == usize::SZ_16);
    assert!(size_of::<Cap<{ CapabilityKind::Frame.value() }>>() == usize::SZ_16);
};

/// 允许发送方建立 Reply 调用链的端点权限。
#[inline(always)]
pub(crate) const fn can_reply(rights: CapRights) -> bool {
    rights.intersects(CapRights::GRANT.union(CapRights::GRANT_REPLY))
}

#[cfg(test)]
mod tests {
    use core::ptr;

    use moa_sizes::Sizes;
    use moa_uapi::CapRights;

    use super::{Cap, CapabilityKind, RawCap};
    use crate::object::{IpiSignalCap, IrqHandlerCap};

    #[test]
    fn capability_tags_start_at_one_and_empty_has_no_kind() {
        assert_eq!(CapabilityKind::Untyped.value(), 1);
        assert_eq!(CapabilityKind::Tcb.value(), 3);
        assert_eq!(CapabilityKind::Zombie.value(), 21);
        assert_eq!(RawCap::NULL.kind(), None);
        assert!(RawCap::NULL.is_empty());
        let reserved = RawCap { data: 0, meta: RawCap::KIND_MASK };
        assert_eq!(reserved.kind(), None);
        assert!(!reserved.is_empty());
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
        assert_eq!(configured.as_raw().address(), address);
        assert_eq!(configured.as_raw().data(), 0);
        assert_eq!(configured.rights(), CapRights::WRITE);
        let restricted = configured.as_raw().with_rights_mask(CapRights::NONE);
        assert!(IpiSignalCap::try_from_configured(&restricted).is_some());
    }

    #[test]
    fn typed_encoding_reserves_the_header_and_borrows_the_original_storage() {
        type Control = Cap<{ CapabilityKind::AsidControl.value() }>;
        type Frame = Cap<{ CapabilityKind::Frame.value() }>;

        // SAFETY: ASID 控制能力只使用公共字段。试写头部的位会被编码器掩掉。
        let raw = unsafe { Control::encode(0, RawCap::HEADER_MASK, CapRights::NONE) }.into_raw();
        assert_eq!(raw.kind(), Some(CapabilityKind::AsidControl));
        assert_eq!(raw.rights(), CapRights::NONE);
        assert!(Frame::try_from_raw(&raw).is_none());
        let control = Control::try_from_raw(&raw).unwrap();
        assert_eq!(control.meta_payload(), 0);
        assert_eq!(ptr::from_ref(control).cast::<RawCap>(), ptr::from_ref(&raw));
    }
}
