//! 静态 TLS 模板布局、原地初始化及只读线程寄存器访问。

use core::{error, fmt, ptr, result, slice};

use moa_sizes::Sizes;

use crate::section;

unsafe extern "C" {
    // 绝对符号的地址数值表示 TLS 对齐要求。
    static __tls_align: u8;
}

/// 读取当前线程的只读自定义值，对应 `UserContext.tpidrro_el0`。
#[inline(always)]
pub fn thread_rodata() -> u64 {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            let value: u64;
            // SAFETY: EL0 可以读取本线程的只读寄存器。
            unsafe {
                core::arch::asm!(
                    "mrs {}, tpidrro_el0",
                    out(reg) value,
                    options(nomem, nostack, preserves_flags),
                );
            }
            value
        }
        _ => { unreachable!() }
    }
}

/// 无效的 TLS 模板布局。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TlsError;

impl fmt::Display for TlsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid TLS image layout")
    }
}

impl error::Error for TlsError {}

/// TLS 布局操作的结果。
pub type Result<T> = result::Result<T, TlsError>;

/// TLS 区域的有效对齐与总大小。
#[derive(Clone, Copy, Debug)]
pub(crate) struct TlsLayout {
    pub(crate) align: usize,
    pub(crate) size: usize,
}

impl TlsLayout {
    const fn new(memory_size: usize, align: usize) -> Result<Self> {
        if !align.is_power_of_two() {
            return Err(TlsError);
        }
        // Variant I 在 TP 后预留 16 字节 ABI 头部，再按 TLS 要求对齐。
        let align = if align < usize::SZ_16 { usize::SZ_16 } else { align };
        match align.checked_add(memory_size) {
            Some(size) if size <= isize::MAX as usize => Ok(Self { align, size }),
            _ => Err(TlsError),
        }
    }

    /// 从当前镜像的 TLS 起始地址及其余链接符号计算区域布局。
    pub(crate) fn current(start: usize) -> Result<Self> {
        let memory_size = section::tbss_end().checked_sub(start).ok_or(TlsError)?;
        let align = &raw const __tls_align as usize;
        Self::new(memory_size, align)
    }

    const fn template_len(&self, start: usize, end: usize) -> Result<usize> {
        match end.checked_sub(start) {
            Some(len) if len <= self.size - self.align => Ok(len),
            _ => Err(TlsError),
        }
    }

    /// area 须满足该布局的容量和对齐要求，且独占可写，与模板分离。
    /// 模板长度不得超过该布局的 TLS 数据区大小。
    const unsafe fn init(&self, data: &[u8], area: *mut u8) -> *mut u8 {
        // SAFETY: 调用者保证存储与模板有效、互不重叠且满足布局边界。
        unsafe {
            ptr::write_bytes(area, 0, self.align);
            let block = area.add(self.align);
            ptr::copy_nonoverlapping(data.as_ptr(), block, data.len());
            ptr::write_bytes(block.add(data.len()), 0, self.size - self.align - data.len());
        }
        area
    }
}

/// 已初始化模板及线程私有区域布局，不分配内存。
///
/// TP 指向 16 字节的 ABI 头部，TLS 数据位于按整体对齐上取整的 TP + 16。
/// 支持高于 16 字节的 TLS 对齐；每个线程分别复制模板并清零剩余区域。
/// 同镜像的线程使用 [`current`](Self::current) 取得模板布局。
/// 创建者用 [`init`](Self::init) 准备存储，再配置目标线程的寄存器。
/// 目标线程恢复前，通过 [`tcb_write_registers`](crate::cap::tcb_write_registers) 写入 TP。
/// TLS 区域、PC、SP 和 TP 全部就绪后才能启动目标线程。
/// 线程开始使用原生 TLS 后保持 TP 不变，调度切换只保存、恢复该线程的同一个 TP。
#[derive(Clone, Copy, Debug)]
pub struct TlsImage {
    data: &'static [u8],
    layout: TlsLayout,
}

impl TlsImage {
    /// 整块区域的字节数，包含 ABI 头部和对齐间隙。
    pub const fn size(&self) -> usize {
        self.layout.size
    }

    /// 区域首地址和 TP 的对齐要求。
    pub const fn align(&self) -> usize {
        self.layout.align
    }

    /// 初始化指定区域并返回 TP，不修改当前线程指针，供创建者准备目标线程的 TLS。
    /// 返回值使用调用者的虚拟地址；跨地址空间传递时，须换成目标线程的映射地址。
    /// 创建者用返回的 TP 配置目标线程的 `TPIDR_EL0`，对应 TCB 现场的槽 35。
    ///
    /// # Safety
    ///
    /// area 须按 `align()` 对齐，指向至少 `size()` 字节的独占可写区域，
    /// 且不与模板重叠；初始化完成后区域由目标线程独占。
    /// 目标线程停止访问 TLS 前，该区域须保持有效，不能借用创建者随后会退出的栈帧。
    /// 初始化写入须在目标线程开始使用 TLS 前对其可见。
    pub const unsafe fn init(&self, area: *mut u8) -> *mut u8 {
        // SAFETY: 调用者保证区域有效且与模板分离，构造时已验证模板长度。
        unsafe { self.layout.init(self.data, area) }
    }

    /// 查询当前镜像的 TLS 区域大小，含 ABI 头部，不构造模板切片。
    /// 与 [`current`](Self::current) 返回布局的 [`size`](Self::size) 相同。
    /// 此接口用于由 `moalinker_std` 链接的 `AArch64` 裸机用户镜像。
    ///
    /// # Errors
    ///
    /// TLS 数据区边界无效、对齐无效或区域大小超限时返回错误。
    pub fn current_size() -> Result<usize> {
        Ok(TlsLayout::current(section::tdata_start())?.size)
    }

    /// 从当前镜像的链接边界取得 TLS 模板布局，不初始化线程存储。
    /// 可在首线程安装 TP 前调用，也可供创建者准备同镜像的新线程。
    /// 模板位于 `moalinker_std` 提供的静态只读映射中，不依赖当前线程的 TP。
    /// 此接口用于 `AArch64` 裸机用户镜像。
    ///
    /// # Errors
    ///
    /// 模板边界无效，或 TLS 区域不满足 [`current_size`](Self::current_size) 的要求时返回错误。
    pub fn current() -> Result<Self> {
        let start = section::tdata_start();
        let layout = TlsLayout::current(start)?;
        let data_len = layout.template_len(start, section::tdata_end())?;
        // SAFETY: moalinker_std 把 TLS 模板放入已映射的只读段，链接符号给出其边界。
        let data = unsafe { slice::from_raw_parts(start as *const u8, data_len) };
        Ok(Self { data, layout })
    }
}

#[cfg(test)]
mod tests {
    use moa_sizes::Sizes;

    use super::TlsLayout;

    #[repr(align(64))]
    struct Area([u8; usize::SZ_256]);

    #[test]
    fn aligned_tls_copies_template_and_zeroes_only_its_region() {
        let layout = TlsLayout::new(50, usize::SZ_64).unwrap();
        assert_eq!(layout.align, usize::SZ_64);
        assert_eq!(layout.size, 114);

        let template = [1, 3, 5, 7];
        let mut first = Area([0xa5; usize::SZ_256]);
        let mut second = Area([0x5a; usize::SZ_256]);
        let first_ptr = first.0.as_mut_ptr();
        let second_ptr = second.0.as_mut_ptr();
        // SAFETY: 两块区域均独立、对齐、容量充足，且不与模板重叠。
        unsafe {
            assert_eq!(layout.init(&template, first_ptr), first_ptr);
            assert_eq!(layout.init(&template, second_ptr), second_ptr);
        }
        assert_eq!(first.0[..64], [0; 64]);
        assert_eq!(first.0[64..68], template);
        assert_eq!(first.0[68..114], [0; 46]);
        assert_eq!(first.0[114..], [0xa5; 142]);
        assert_eq!(second.0[114..], [0x5a; 142]);
        first.0[64] = 99;
        assert_eq!(first.0[64], 99);
        assert_eq!(second.0[64], 1);
    }

    #[test]
    fn empty_tls_keeps_the_aarch64_abi_header() {
        let layout = TlsLayout::new(0, 1).unwrap();
        assert_eq!(layout.align, usize::SZ_16);
        assert_eq!(layout.size, usize::SZ_16);
    }

    #[test]
    fn tls_layout_accepts_the_largest_valid_region() {
        let max_size = isize::MAX as usize;
        let layout = TlsLayout::new(max_size - usize::SZ_64, usize::SZ_64).unwrap();
        assert_eq!(layout.align, usize::SZ_64);
        assert_eq!(layout.size, max_size);
    }

    #[test]
    fn malformed_tls_layouts_are_rejected_before_writing() {
        assert!(TlsLayout::new(0, 0).is_err());
        assert!(TlsLayout::new(0, 3).is_err());
        assert!(TlsLayout::new(usize::MAX, usize::SZ_16).is_err());
        assert!(TlsLayout::new(isize::MAX as usize, usize::SZ_16).is_err());
        assert!(TlsLayout::new(0, 1 << (usize::BITS - 1)).is_err());
    }

    #[test]
    fn template_bounds_must_fit_in_tls_data() {
        let layout = TlsLayout::new(1, usize::SZ_16).unwrap();
        assert_eq!(layout.template_len(100, 101), Ok(1));
        assert!(layout.template_len(100, 102).is_err());
        assert!(layout.template_len(100, 99).is_err());
    }
}
