// SPDX-License-Identifier: Apache-2.0
//! 内核能力的双字表示及 `CSpace` 查找。

use core::mem::size_of;
use core::ptr;

use moa_sizes::Sizes;
use moa_types::{newtype, repr_enum};
use moa_uapi::{CapData, CapRights, ErrorCode, LookupError, PhysRange, UntypedOp};

use super::InvocationError;
use crate::mmap;

repr_enum! {
    /// 内核能力种类，不作为用户 ABI 编号。
    pub(crate) enum CapabilityKind: u64, start = 0, step = 1 {
        /// 空能力。
        Null,
        /// 未重类型化内存。
        Untyped,
        /// 只允许创建子 Untyped 或 Frame 的共享 RAM。
        SharedUntyped,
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
        /// 调度上下文。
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
        /// 软件断点持有的内部代码页引用。
        DebugPatch,
        /// 等待渐进清理的内部对象。
        Zombie,
    }
}

/// 初始 Untyped 的常驻描述符，同一区间的能力副本共用首次清零进度。
pub(crate) struct UntypedRegion {
    range: PhysRange,
    /// 私有 RAM 从起点到此偏移已完成首次清零，已分配的前缀在重用时另行重置。
    pub(super) initialized: u64,
}

impl UntypedRegion {
    pub(crate) const fn new(range: PhysRange) -> Self {
        Self { range, initialized: 0 }
    }
}

newtype! {
    /// Frame、PageTable 和 VSpace 能力的映射记录。ASID 为零表示未映射。
    pub(crate) struct Mapping(u64);
}

impl Mapping {
    pub(super) const NONE: Self = Self::from(0);

    pub(crate) const fn new(asid: u16, address: u64) -> Self {
        Self::from((address << 16) | asid as u64)
    }

    pub(crate) const fn asid(self) -> u16 {
        (self.value() & 0xffff) as u16
    }

    pub(super) const fn vaddr(self) -> u64 {
        self.value() >> 16
    }
}

/// 内核能力，固定为两个机器字。
///
/// 第一个字按能力类型保存 badge、guard、分配游标或映射信息。
/// 第二个字保存 48 位物理地址、5 位类型、4 位权限、6 位大小和设备位。
/// 内核对象在目标侧通过高地址直映解引用。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Capability {
    data: u64,
    meta: u64,
}

impl Capability {
    const ADDRESS_MASK: u64 = (1 << 48) - 1;
    const DEVICE_BIT: u64 = 1 << 63;
    const DIRECT_MAP: u64 = mmap::RAM_VIRT_BASE;
    const KIND_MASK: u64 = 0x1f << Self::KIND_SHIFT;
    const KIND_SHIFT: u32 = 48;
    /// 空能力的全零表示。
    pub(crate) const NULL: Self = Self { data: 0, meta: 0 };
    const RIGHTS_SHIFT: u32 = 53;
    const SIZE_SHIFT: u32 = 57;
    const EXACT_UNTYPED: u8 = 1;

    pub(crate) const fn is_untyped(&self) -> bool {
        matches!(self.kind(), CapabilityKind::Untyped | CapabilityKind::SharedUntyped)
    }

    /// 创建子 Untyped。能装入 32 位的长度和游标均按 8 字节计，放在同一个数据字内。
    ///
    /// # Safety
    /// 物理范围已验证为独占。超过精确编码上限的大小必须为 2 的幂。
    pub(super) unsafe fn child_untyped(parent: &Self, physical: u64, size: u64) -> Self {
        let (bits, data) = if size <= UntypedOp::MAX_EXACT_SIZE {
            (Self::EXACT_UNTYPED, (size / u64::SZ_8) << u32::BITS)
        } else {
            (u8::try_from(size.trailing_zeros()).unwrap(), 0)
        };
        // SAFETY: 范围已由 Retype 验证，内存类型和设备属性沿用父能力。
        unsafe { Self::new(parent.kind(), physical, data, CapRights::ALL, bits, parent.device()) }
    }

    /// Untyped 的物理起点和字节数。大小位为零表示初始区间描述符。
    pub(super) fn untyped_bounds(&self) -> (u64, u64) {
        match self.size_bits() {
            0 => {
                // SAFETY: 初始能力的区间边界在启动时写定，描述符由本核保活。
                let range = unsafe { &(*self.pointer::<UntypedRegion>()).range };
                (range.start.value(), range.end.value() - range.start.value())
            },
            bits if bits == u64::from(Self::EXACT_UNTYPED) => {
                (self.address(), (self.data >> u32::BITS) * u64::SZ_8)
            },
            bits => (self.address(), 1 << bits),
        }
    }

    pub(super) fn untyped_cursor(&self) -> u64 {
        if self.size_bits() == u64::from(Self::EXACT_UNTYPED) {
            (self.data & u64::from(u32::MAX)) * u64::SZ_8
        } else {
            self.data
        }
    }

    /// 更新字节游标。
    ///
    /// # Safety
    /// 能力须为 Untyped，游标按 8 字节对齐且不超过其长度。
    #[must_use]
    pub(super) unsafe fn with_untyped_cursor(&self, cursor: u64) -> Self {
        let data = if self.size_bits() == u64::from(Self::EXACT_UNTYPED) {
            (self.data & !u64::from(u32::MAX)) | (cursor / u64::SZ_8)
        } else {
            cursor
        };
        Self { data, meta: self.meta }
    }

    /// 创建由内核授予的能力。
    ///
    /// # Safety
    ///
    /// 地址必须指向与 kind 一致的已初始化对象，并在所有能力销毁之前有效。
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
        let address =
            if address >= Self::DIRECT_MAP { address - Self::DIRECT_MAP } else { address };
        Self {
            data,
            meta: (address & Self::ADDRESS_MASK)
                | (kind.value() << Self::KIND_SHIFT)
                | ((rights.value() & CapRights::ALL.value()) << Self::RIGHTS_SHIFT)
                | ((size_bits as u64 & 63) << Self::SIZE_SHIFT)
                | if device { Self::DEVICE_BIT } else { 0 },
        }
    }

    /// 返回能力的实际种类。
    #[inline(always)]
    pub(crate) const fn kind(&self) -> CapabilityKind {
        match CapabilityKind::try_from((self.meta & Self::KIND_MASK) >> Self::KIND_SHIFT) {
            Some(kind) => kind,
            None => CapabilityKind::Null,
        }
    }

    /// 同时匹配能力类型的编码和所需的全部权限位。
    #[inline(always)]
    pub(super) const fn permits(&self, kind: CapabilityKind, rights: CapRights) -> bool {
        let required = rights.value() << Self::RIGHTS_SHIFT;
        let mask = Self::KIND_MASK | required;
        self.meta & mask == (kind.value() << Self::KIND_SHIFT) | required
    }

    /// 端点允许发送消息并建立 Reply 调用链。
    #[inline(always)]
    pub(super) const fn can_call_endpoint(&self) -> bool {
        self.permits(CapabilityKind::Endpoint, CapRights::WRITE) && can_reply(self.rights())
    }

    /// 读取该种类解释的权限位。
    #[inline(always)]
    pub(crate) const fn rights(&self) -> CapRights {
        CapRights::from((self.meta >> Self::RIGHTS_SHIFT) & CapRights::ALL.value())
    }

    /// 读取完整的 badge 或其他类型专用数据。
    #[inline(always)]
    pub(crate) const fn data(&self) -> u64 {
        self.data
    }

    pub(crate) const fn mapping(&self) -> Mapping {
        Mapping::from(self.data)
    }

    /// 调用方须使映射记录与能力对应的页表操作一致。
    #[must_use]
    pub(super) const unsafe fn with_mapping(&self, mapping: Mapping) -> Self {
        // SAFETY: 调用方负责维护映射记录。
        unsafe { self.with_data(mapping.value()) }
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

/// 能力槽，能力与派生关系各占两个机器字。
///
/// 槽地址在移动能力时保持不变。槽内存由所属内核对象持有。
#[repr(C)]
#[derive(Debug)]
pub(crate) struct CapabilitySlot {
    pub(crate) cap: Capability,
    pub(crate) previous: *mut Self,
    pub(crate) next_flags: usize,
}

impl CapabilitySlot {
    /// 构造没有派生关系的槽；非空能力用于初始能力授予。
    pub(crate) const fn new(cap: Capability) -> Self {
        Self {
            cap,
            previous: ptr::null_mut(),
            next_flags: if matches!(cap.kind(), CapabilityKind::Null) { 0 } else { 3 },
        }
    }
}

/// 预解码根节点。每个地址仍须通过 guard 校验才能取得其槽。
#[inline(always)]
pub(super) unsafe fn root_lookup(
    root: &Capability,
) -> impl Fn(u64) -> Option<*mut CapabilitySlot> + use<> {
    let radix = root.size_bits();
    let data = CapData::from(root.data());
    let full = root.kind() == CapabilityKind::CNode && radix + data.guard_size() == 64;
    let guard = data.guard();
    let base = root.pointer::<CapabilitySlot>();
    move |address| {
        if !full || address >> radix != guard {
            return None;
        }
        let index = address - (guard << radix);
        // SAFETY: 调用方保活根节点。去掉已验证的前缀后，下标落在槽表内。
        Some(unsafe { base.add(usize::try_from(index).unwrap()) })
    }
}

#[inline(always)]
unsafe fn root_slots<const N: usize>(
    root: &Capability,
    addresses: &[u64; N],
) -> Option<[*mut CapabilitySlot; N]> {
    // SAFETY: 调用者保活本次查找经过的所有节点。
    let lookup = unsafe { root_lookup(root) };
    let mut slots = [ptr::null_mut(); N];
    for (slot, &address) in slots.iter_mut().zip(addresses) {
        *slot = lookup(address)?;
    }
    Some(slots)
}

/// 从同一 `CSpace` 解析端点和回复能力。一级 `CNode` 共用 radix、guard 和槽表基址。
#[inline(always)]
pub(super) unsafe fn lookup_ipc_pair(
    root: &Capability,
    endpoint: u64,
    reply: u64,
) -> Option<(&Capability, &Capability)> {
    // SAFETY: 调用者保活本核的 CSpace，返回的共享引用存续期间，已解析的能力槽须保持有效且不被改写。
    unsafe {
        let [endpoint_slot, reply_slot] = if let Some(slots) = root_slots(root, &[endpoint, reply])
        {
            slots
        } else {
            [lookup_nested(root, endpoint), lookup_nested(root, reply)]
        };
        Some((&endpoint_slot.as_ref()?.cap, &reply_slot.as_ref()?.cap))
    }
}

/// 同一 `CSpace` 中的快速查找共用根节点解码，失败时返回空指针并交给慢路径。
///
/// # Safety
///
/// 查找期间，调用方须保活根节点和可达的能力槽，并保持节点布局不变。
#[inline(always)]
pub(super) unsafe fn slot_lookup(root: &Capability) -> impl Fn(u64) -> *mut CapabilitySlot {
    // SAFETY: 调用方保证根节点和后备槽有效。
    let lookup = unsafe { root_lookup(root) };
    move |address| {
        // SAFETY: 非一级地址按相同的有效性约束逐层解析。
        lookup(address).unwrap_or_else(|| unsafe { lookup_nested(root, address) })
    }
}

#[inline(never)]
unsafe fn lookup_nested(root: &Capability, address: u64) -> *mut CapabilitySlot {
    // SAFETY: 调用方保活所有可达节点，成功时返回已验证的槽。
    unsafe { walk_cspace(root, address, 64, false).unwrap_or(ptr::null_mut()) }
}

/// 慢路径的 `CSpace` 寻址，支持 `CNode` 方法要求的精确深度。
///
/// # Errors
///
/// 返回完整的 guard、深度和缺失根节点错误。
///
/// # Safety
///
/// root 及其可达 `CNode` 必须满足 `Capability::new` 的对象有效性要求。
#[inline(always)]
pub(crate) unsafe fn lookup_slot(
    root: &Capability,
    address: u64,
    depth: u64,
    exact: bool,
    source: bool,
) -> Result<*mut CapabilitySlot, InvocationError> {
    if !(1..=64).contains(&depth) {
        return Err(InvocationError::range(1, 64));
    }
    // SAFETY: 根和可达槽由调用方保活，深度已经校验。
    let result = unsafe {
        if depth == 64 {
            lookup_address(root, address, exact)
        } else {
            walk_cspace(root, address, depth, exact)
        }
    };
    result.map_err(|reason| InvocationError::Lookup { source, reason })
}

/// 解析完整的能力地址。根及其可达槽须在查找期间保持有效。
pub(super) unsafe fn lookup_address(
    root: &Capability,
    address: u64,
    exact: bool,
) -> Result<*mut CapabilitySlot, LookupError> {
    // SAFETY: 一级查找和嵌套查找使用同一个有效根。
    unsafe {
        if let Some([slot]) = root_slots(root, &[address]) {
            return Ok(slot);
        }
        walk_cspace(root, address, 64, exact)
    }
}

unsafe fn walk_cspace(
    mut root: &Capability,
    address: u64,
    depth: u64,
    exact: bool,
) -> Result<*mut CapabilitySlot, LookupError> {
    if root.kind() != CapabilityKind::CNode {
        return Err(LookupError::InvalidRoot);
    }
    let mut remaining = depth;
    loop {
        let data = CapData::from(root.data());
        let guard_bits = data.guard_size();
        let radix = root.size_bits();
        if guard_bits > remaining
            || (guard_bits != 0
                && (address >> (remaining - guard_bits)) & mask(guard_bits) != data.guard())
        {
            return Err(LookupError::GuardMismatch {
                bits_left: u8::try_from(remaining).unwrap(),
                guard_bits: u8::try_from(guard_bits).unwrap(),
                guard: data.guard(),
            });
        }
        if radix == 0 || guard_bits + radix > remaining {
            return Err(LookupError::DepthMismatch {
                bits_left: u8::try_from(remaining).unwrap(),
                required_bits: u8::try_from(guard_bits + radix).unwrap(),
            });
        }
        remaining -= guard_bits + radix;
        let index = (address >> remaining) & mask(radix);
        let index = usize::try_from(index).map_err(|_| LookupError::DepthMismatch {
            bits_left: u8::try_from(remaining).unwrap(),
            required_bits: u8::try_from(radix).unwrap(),
        })?;
        // SAFETY: radix 限制槽下标，CNode 存储的有效性由调用方保证。
        let slot = unsafe { root.pointer::<CapabilitySlot>().add(index) };
        if remaining == 0 {
            return Ok(slot);
        }
        // SAFETY: slot 指向上一行已经检查范围的有效能力槽。
        root = unsafe { &(*slot).cap };
        if root.kind() != CapabilityKind::CNode {
            if exact {
                return Err(LookupError::DepthMismatch {
                    bits_left: u8::try_from(remaining).unwrap(),
                    required_bits: 0,
                });
            }
            return Ok(slot);
        }
    }
}

const fn mask(bits: u64) -> u64 {
    u64::MAX >> (64 - bits)
}

const _: () = {
    assert!(size_of::<Capability>() == usize::SZ_16);
    assert!(size_of::<CapabilitySlot>() == usize::SZ_32);
};

/// 允许发送方建立 Reply 调用链的端点权限。
#[inline(always)]
pub(super) const fn can_reply(rights: CapRights) -> bool {
    rights.intersects(CapRights::GRANT.union(CapRights::GRANT_REPLY))
}

/// 查找用于创建能力的空目标槽。调用方须保活根 `CNode` 及其可达槽。
pub(super) unsafe fn lookup_empty_slot(
    root: &Capability,
    address: u64,
    depth: u64,
) -> Result<*mut CapabilitySlot, InvocationError> {
    // SAFETY: 调用方持有本核 CSpace，查找成功后槽在本次调用期间保持有效。
    let slot = unsafe { lookup_slot(root, address, depth, true, false)? };
    if unsafe { (*slot).cap.kind() } != CapabilityKind::Null {
        return Err(InvocationError::new(ErrorCode::DeleteFirst));
    }
    Ok(slot)
}

#[cfg(test)]
mod tests {
    use core::array;

    use moa_sizes::Sizes;
    use moa_uapi::{CapData, CapRights, ObjectType, PhysRange, UntypedOp};

    use super::{Capability, CapabilityKind, CapabilitySlot, UntypedRegion, lookup_ipc_pair};
    use crate::syscall::{Endpoint, Reply};

    #[test]
    fn untyped_bounds_survive_cursor_updates_at_both_encoding_limits() {
        let max = 1 << ObjectType::MAX_SIZE_BITS;
        let mut region = UntypedRegion::new(PhysRange::new(u64::SZ_8, u64::SZ_8 + max));
        // SAFETY: 测试只检查能力编码，模拟区间不会被解引用。
        unsafe {
            let parent = Capability::new(
                CapabilityKind::Untyped,
                &raw mut region as u64,
                0,
                CapRights::ALL,
                0,
                true,
            );
            for size in [UntypedOp::MAX_EXACT_SIZE, max] {
                let cap = Capability::child_untyped(&parent, u64::SZ_8, size);
                let consumed = cap.with_untyped_cursor(size);
                assert_eq!(consumed.untyped_bounds(), (u64::SZ_8, size));
                assert_eq!(consumed.untyped_cursor(), size);
                assert_eq!(consumed.with_untyped_cursor(0), cap);
                assert!(consumed.device());
            }
        }
    }

    #[test]
    fn ipc_pair_checks_both_guards_and_walks_nested_cnodes() {
        let mut endpoint = Endpoint::new();
        let mut reply = Reply::new();
        let mut slots: [_; 4] = array::from_fn(|_| CapabilitySlot::new(Capability::NULL));
        let mut roots: [_; 2] = array::from_fn(|_| CapabilitySlot::new(Capability::NULL));
        // SAFETY: 所有能力引用的对象及槽表均在测试期间存活。
        unsafe {
            let ep = Capability::new(
                CapabilityKind::Endpoint,
                (&raw mut endpoint) as u64,
                0,
                CapRights::WRITE,
                0,
                false,
            );
            let rp = Capability::new(
                CapabilityKind::Reply,
                (&raw mut reply) as u64,
                0,
                CapRights::NONE,
                0,
                false,
            );
            slots[1].cap = ep;
            slots[2].cap = rp;
            let cnode = |slots: *mut CapabilitySlot, radix, guard, bits| {
                Capability::new(
                    CapabilityKind::CNode,
                    slots as u64,
                    CapData::cnode(guard, bits).value(),
                    CapRights::NONE,
                    radix,
                    false,
                )
            };
            let flat = cnode(slots.as_mut_ptr(), 2, 9, 62);
            assert_eq!(lookup_ipc_pair(&flat, 37, 38), Some((&ep, &rp)));
            assert_eq!(lookup_ipc_pair(&flat, 33, 38), None);
            assert_eq!(lookup_ipc_pair(&flat, 37, 34), None);
            roots[0].cap = cnode(slots.as_mut_ptr(), 2, 0, 0);
            let nested = cnode(roots.as_mut_ptr(), 1, 9, 61);
            assert_eq!(lookup_ipc_pair(&nested, 73, 74), Some((&ep, &rp)));
            assert_eq!(lookup_ipc_pair(&nested, 73, 66), None);
        }
    }
}
