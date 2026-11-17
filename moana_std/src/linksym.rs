//! 当前用户镜像的段边界和 TLS 对齐接口。

use crate::rt;

/// `.text` 代码段的起始地址。
#[inline(always)]
pub fn text_start() -> usize {
    rt::text_start()
}

/// `.text` 代码段的结束地址。
#[inline(always)]
pub fn text_end() -> usize {
    rt::text_end()
}

/// `.rodata` 只读数据段的起始地址，不包含后续构造、析构表和 TLS 模板。
#[inline(always)]
pub fn rodata_start() -> usize {
    rt::rodata_start()
}

/// `.rodata` 只读数据段的结束地址。
#[inline(always)]
pub fn rodata_end() -> usize {
    rt::rodata_end()
}

/// 已初始化 TLS 模板的起始地址。
#[inline(always)]
pub fn tdata_start() -> usize {
    rt::tdata_start()
}

/// 已初始化模板的结束地址，不包含其后到 `.tbss` 的对齐填充。
#[inline(always)]
pub fn tdata_end() -> usize {
    rt::tdata_end()
}

/// `.tbss` 零初始化 TLS 段的起始地址，可能与 `.tdata` 之间存在对齐填充。
#[inline(always)]
pub fn tbss_start() -> usize {
    rt::tbss_start()
}

/// `.tbss` 的结束地址，也是 TLS 数据区的结束地址。
#[inline(always)]
pub fn tbss_end() -> usize {
    rt::tbss_end()
}

/// TLS 对齐值，由链接脚本按段对齐要求计算，至少为 16 字节。
#[inline(always)]
pub fn tls_align() -> usize {
    rt::tls_align()
}

/// `.data` 已初始化可写数据段的起始地址。
#[inline(always)]
pub fn data_start() -> usize {
    rt::data_start()
}

/// `.data` 已初始化可写数据段的结束地址。
#[inline(always)]
pub fn data_end() -> usize {
    rt::data_end()
}

/// `.bss` 零初始化数据段的起始地址，由加载者清零。
#[inline(always)]
pub fn bss_start() -> usize {
    rt::bss_start()
}

/// `.bss` 零初始化数据段的结束地址。
#[inline(always)]
pub fn bss_end() -> usize {
    rt::bss_end()
}
