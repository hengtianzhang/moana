//! 静态 TLS 模板布局与原地初始化，不修改线程寄存器或转移执行流程。

use core::{error, fmt, ptr, result, slice};

use moa_sizes::Sizes;

use crate::linksym;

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

/// 已初始化模板及线程私有区域布局，不分配内存。
///
/// TP 指向 16 字节的 ABI 头部，TLS 数据位于按整体对齐上取整的 TP + 16。
/// 支持高于 16 字节的 TLS 对齐；每个线程分别复制模板并清零剩余区域。
/// 同镜像的线程使用 [`current`](Self::current) 取得模板布局。
/// 创建者用 [`init`](Self::init) 准备存储，再配置目标线程的寄存器。
/// 目标线程恢复前，将目标地址空间中的 TP 写入其 `UserContext.integer.tpidr_el0`。
/// TLS 区域、PC、SP 和 TP 全部就绪后才能启动目标线程。
/// 线程开始使用原生 TLS 后保持 TP 不变，调度切换只保存、恢复该线程的同一个 TP。
#[derive(Clone, Copy, Debug)]
pub struct TlsImage<'a> {
    data: &'a [u8],
    align: usize,
    size: usize,
}

impl<'a> TlsImage<'a> {
    /// 根据 ELF TLS 模板建立布局。
    ///
    /// # Errors
    ///
    /// 对齐不是非零的 2 的幂、模板超过总大小，或区域大小溢出时返回错误。
    pub const fn new(data: &'a [u8], memory_size: usize, align: usize) -> Result<Self> {
        if data.len() > memory_size {
            return Err(TlsError);
        }
        match area_size(memory_size, align) {
            // ABI 头部占用一个对齐单位，其大小也是区域的对齐要求。
            Ok(size) => Ok(Self { data, align: size - memory_size, size }),
            Err(err) => Err(err),
        }
    }

    /// 整块区域的字节数，包含 ABI 头部和对齐间隙。
    pub const fn size(self) -> usize {
        self.size
    }

    /// 区域首地址和 TP 的对齐要求。
    pub const fn align(self) -> usize {
        self.align
    }

    /// 初始化指定区域并返回 TP，不修改当前线程指针，供创建者准备目标线程的 TLS。
    /// 返回值使用调用者的虚拟地址；跨地址空间传递时，须换成目标线程的映射地址。
    /// 用 [`UserContext::WORDS`](crate::cap::UserContext::WORDS) 写入目标线程的全部寄存器，
    /// 才能包含末尾的 `tpidr_el0`；此操作不绑定 IPC buffer 或设置其中的用户指针。
    ///
    /// # Safety
    ///
    /// area 须按 `align()` 对齐，指向至少 `size()` 字节的独占可写区域，
    /// 且不与模板重叠；初始化完成后区域由目标线程独占。
    /// 目标线程停止访问 TLS 前，该区域须保持有效，不能借用创建者随后会退出的栈帧。
    /// 初始化写入须在目标线程开始使用 TLS 前对其可见。
    pub const unsafe fn init(self, area: *mut u8) -> *mut u8 {
        // SAFETY: 调用者保证存储有效且与模板不重叠，构造时已验证大小。
        unsafe {
            ptr::write_bytes(area, 0, self.align);
            let block = area.add(self.align);
            ptr::copy_nonoverlapping(self.data.as_ptr(), block, self.data.len());
            ptr::write_bytes(
                block.add(self.data.len()),
                0,
                self.size - self.align - self.data.len(),
            );
        }
        area
    }
}

impl TlsImage<'static> {
    /// 查询当前镜像的 TLS 区域大小，含 ABI 头部，不构造模板切片。
    /// 与 [`current`](Self::current) 返回布局的 [`size`](Self::size) 相同。
    ///
    /// # Errors
    ///
    /// 对齐无效或区域大小溢出时返回错误。
    ///
    /// # Panics
    ///
    /// 在 `AArch64` 裸机用户态以外的目标上调用时触发 unreachable。
    pub fn current_size() -> Result<usize> {
        let memory_size = linksym::tbss_end() - linksym::tdata_start();
        area_size(memory_size, linksym::tls_align())
    }

    /// 从当前镜像的链接边界取得 TLS 模板布局，不初始化线程存储。
    /// 可在首线程安装 TP 前调用，也可供创建者准备同镜像的新线程。
    /// 模板位于 `moalinker_std` 提供的静态只读映射中，不依赖当前线程的 TP。
    ///
    /// # Errors
    ///
    /// 模板布局不满足 [`new`](Self::new) 的要求时返回错误。
    ///
    /// # Panics
    ///
    /// 在 `AArch64` 裸机用户态以外的目标上调用时触发 unreachable。
    pub fn current() -> Result<Self> {
        let size = Self::current_size()?;
        // 链接器给出的对齐至少为 16 字节，与区域 ABI 头部大小一致。
        let align = linksym::tls_align();
        let start = linksym::tdata_start();
        let data_len = linksym::tdata_end() - start;
        if data_len > size - align {
            return Err(TlsError);
        }
        // SAFETY: moalinker_std 把 TLS 模板放入已映射的只读段，链接符号给出其边界。
        let data = unsafe { slice::from_raw_parts(start as *const u8, data_len) };
        Ok(Self { data, align, size })
    }
}

/// 计算包含 ABI 头部的 TLS 区域大小，供模板构造与启动空间查询共用。
const fn area_size(memory_size: usize, align: usize) -> Result<usize> {
    if !align.is_power_of_two() {
        return Err(TlsError);
    }
    // Variant I 在 TP 后预留 16 字节 ABI 头部，再按 TLS 要求对齐。
    let align = if align < usize::SZ_16 { usize::SZ_16 } else { align };
    match align.checked_add(memory_size) {
        Some(size) if size <= isize::MAX as usize => Ok(size),
        _ => Err(TlsError),
    }
}
