//! 用户链接脚本的完整段边界和 TLS 对齐符号。
//!
//! 原始符号仅在本模块声明，通过函数取得边界地址或绝对符号值。
//! 取址不读取符号处的内存，也不构造切片或分配内存。
//! 所有结束地址均为排他边界；空段的起止地址相等，不能据此解引用。

use core::cfg_select;

/// 构造、析构表的元素：C ABI 无参函数。
pub(super) type ArrayFn = unsafe extern "C" fn();

#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = ""))]
unsafe extern "C" {
    static __text_start: u8;
    static __text_end: u8;
    static __rodata_start: u8;
    static __rodata_end: u8;
    static __init_array_start: ArrayFn;
    static __init_array_end: ArrayFn;
    static __fini_array_start: ArrayFn;
    static __fini_array_end: ArrayFn;
    static __tdata_start: u8;
    static __tdata_end: u8;
    static __tbss_start: u8;
    static __tbss_end: u8;
    // 绝对符号：其地址数值表示对齐要求，不指向实际存储。
    static __tls_align: u8;
    static __data_start: u8;
    static __data_end: u8;
    static __bss_start: u8;
    static __bss_end: u8;
}

/// `.text` 代码段的起始地址。
#[inline(always)]
pub(crate) fn text_start() -> usize {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            &raw const __text_start as usize
        }
        _ => { unreachable!() }
    }
}

/// `.text` 代码段的结束地址。
#[inline(always)]
pub(crate) fn text_end() -> usize {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            &raw const __text_end as usize
        }
        _ => { unreachable!() }
    }
}

/// `.rodata` 只读数据段的起始地址，不包含后续构造、析构表和 TLS 模板。
#[inline(always)]
pub(crate) fn rodata_start() -> usize {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            &raw const __rodata_start as usize
        }
        _ => { unreachable!() }
    }
}

/// `.rodata` 只读数据段的结束地址。
#[inline(always)]
pub(crate) fn rodata_end() -> usize {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            &raw const __rodata_end as usize
        }
        _ => { unreachable!() }
    }
}

/// 构造函数表起点；空表时等于 [`init_array_end`]。
#[inline(always)]
pub(super) const fn init_array_start() -> *const ArrayFn {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            &raw const __init_array_start
        }
        _ => { unreachable!() }
    }
}

/// 构造函数表末元素之后的边界，不能解引用。
#[inline(always)]
pub(super) const fn init_array_end() -> *const ArrayFn {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            &raw const __init_array_end
        }
        _ => { unreachable!() }
    }
}

/// 析构函数表起点；空表时等于 [`fini_array_end`]。
#[inline(always)]
pub(super) const fn fini_array_start() -> *const ArrayFn {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            &raw const __fini_array_start
        }
        _ => { unreachable!() }
    }
}

/// 析构函数表末元素之后的边界，不能解引用。
#[inline(always)]
pub(super) const fn fini_array_end() -> *const ArrayFn {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            &raw const __fini_array_end
        }
        _ => { unreachable!() }
    }
}

/// 已初始化 TLS 模板的起始地址。
#[inline(always)]
pub(crate) fn tdata_start() -> usize {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            &raw const __tdata_start as usize
        }
        _ => { unreachable!() }
    }
}

/// 已初始化模板的结束地址，不包含其后到 `.tbss` 的对齐填充。
#[inline(always)]
pub(crate) fn tdata_end() -> usize {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            &raw const __tdata_end as usize
        }
        _ => { unreachable!() }
    }
}

/// `.tbss` 零初始化 TLS 段的起始地址，可能与 `.tdata` 之间存在对齐填充。
#[inline(always)]
pub(crate) fn tbss_start() -> usize {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            &raw const __tbss_start as usize
        }
        _ => { unreachable!() }
    }
}

/// `.tbss` 的结束地址，也是 TLS 数据区的结束地址。
#[inline(always)]
pub(crate) fn tbss_end() -> usize {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            &raw const __tbss_end as usize
        }
        _ => { unreachable!() }
    }
}

/// TLS 对齐值，由链接脚本按段对齐要求计算，至少为 16 字节。
#[inline(always)]
pub(crate) fn tls_align() -> usize {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            &raw const __tls_align as usize
        }
        _ => { unreachable!() }
    }
}

/// `.data` 已初始化可写数据段的起始地址。
#[inline(always)]
pub(crate) fn data_start() -> usize {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            &raw const __data_start as usize
        }
        _ => { unreachable!() }
    }
}

/// `.data` 已初始化可写数据段的结束地址。
#[inline(always)]
pub(crate) fn data_end() -> usize {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            &raw const __data_end as usize
        }
        _ => { unreachable!() }
    }
}

/// `.bss` 零初始化数据段的起始地址，由加载者清零。
#[inline(always)]
pub(crate) fn bss_start() -> usize {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            &raw const __bss_start as usize
        }
        _ => { unreachable!() }
    }
}

/// `.bss` 零初始化数据段的结束地址。
#[inline(always)]
pub(crate) fn bss_end() -> usize {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            &raw const __bss_end as usize
        }
        _ => { unreachable!() }
    }
}
