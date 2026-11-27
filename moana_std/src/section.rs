//! 当前用户镜像各 ELF 节的边界。
//!
//! 边界由 `moalinker_std` 生成的用户链接脚本定义。
//! 各节的结束地址为排他边界，空节的起止地址相等。
//! 查询函数直接取得符号地址，不读取符号处的内存。

unsafe extern "C" {
    static __text_start: u8;
    static __text_end: u8;
    static __rodata_start: u8;
    static __rodata_end: u8;
    static __tdata_start: u8;
    static __tdata_end: u8;
    static __tbss_start: u8;
    static __tbss_end: u8;
    static __data_start: u8;
    static __data_end: u8;
    static __bss_start: u8;
    static __bss_end: u8;
}

/// `.text` 代码段的起始地址。
#[inline(always)]
pub fn text_start() -> usize {
    &raw const __text_start as usize
}

/// `.text` 代码段的结束地址。
#[inline(always)]
pub fn text_end() -> usize {
    &raw const __text_end as usize
}

/// `.rodata` 只读数据段的起始地址，不包含后续构造、析构表和 TLS 模板。
#[inline(always)]
pub fn rodata_start() -> usize {
    &raw const __rodata_start as usize
}

/// `.rodata` 只读数据段的结束地址。
#[inline(always)]
pub fn rodata_end() -> usize {
    &raw const __rodata_end as usize
}

/// 已初始化 TLS 模板的起始地址。
#[inline(always)]
pub fn tdata_start() -> usize {
    &raw const __tdata_start as usize
}

/// 已初始化模板的结束地址，不包含其后到 `.tbss` 的对齐填充。
#[inline(always)]
pub fn tdata_end() -> usize {
    &raw const __tdata_end as usize
}

/// `.tbss` 零初始化 TLS 段的起始地址，可能与 `.tdata` 之间存在对齐填充。
#[inline(always)]
pub fn tbss_start() -> usize {
    &raw const __tbss_start as usize
}

/// `.tbss` 的结束地址，也是 TLS 数据区的结束地址。
#[inline(always)]
pub fn tbss_end() -> usize {
    &raw const __tbss_end as usize
}

/// `.data` 已初始化可写数据段的起始地址。
#[inline(always)]
pub fn data_start() -> usize {
    &raw const __data_start as usize
}

/// `.data` 已初始化可写数据段的结束地址。
#[inline(always)]
pub fn data_end() -> usize {
    &raw const __data_end as usize
}

/// `.bss` 零初始化数据段的起始地址，由加载者清零。
#[inline(always)]
pub fn bss_start() -> usize {
    &raw const __bss_start as usize
}

/// `.bss` 零初始化数据段的结束地址。
#[inline(always)]
pub fn bss_end() -> usize {
    &raw const __bss_end as usize
}
