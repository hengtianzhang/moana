//! 函数与静态变量的段标记宏。
//!
//! 段属性仅在 `AArch64` 裸机 `softfloat` 目标生效。链接脚本须收集对应输入段，
//! 并遵守启动段的生命周期要求。

mod section;

use proc_macro::TokenStream;
use syn::Error;

fn finish(result: syn::Result<proc_macro2::TokenStream>) -> TokenStream {
    result.unwrap_or_else(Error::into_compile_error).into()
}

/// 在 `AArch64` 裸机 `softfloat` 目标上将函数标记为裸函数。
/// 该目标上的函数体必须只含一次 `naked_asm!` 调用。
#[proc_macro_attribute]
pub fn naked(attr: TokenStream, item: TokenStream) -> TokenStream {
    finish(section::expand_naked(attr.into(), item.into()))
}

/// 将函数放入 `.head.text`，供 MMU 开启前的代码调用。
/// 公开函数必须声明为 `unsafe`。调用方须确保 MMU 关闭时可访问该段。
#[proc_macro_attribute]
pub fn head(attr: TokenStream, item: TokenStream) -> TokenStream {
    finish(section::expand_fn(attr.into(), item.into(), &section::HEAD))
}

/// 将内核异常向量表放入 `.trap.head`，位于常驻代码的起点。
/// 只允许私有或受限可见性的函数。
#[proc_macro_attribute]
pub fn trap_head(attr: TokenStream, item: TokenStream) -> TokenStream {
    finish(section::expand_fn(attr.into(), item.into(), &section::TRAP_HEAD))
}

/// 将异常处理函数放入 `.trap.text`，可与 `#[moa_sec_macros::naked]` 配合使用。
/// 只允许私有或受限可见性的函数。
#[proc_macro_attribute]
pub fn trap(attr: TokenStream, item: TokenStream) -> TokenStream {
    finish(section::expand_fn(attr.into(), item.into(), &section::TRAP))
}

/// 将启动函数放入 `.init.text`，并添加 `#[inline(never)]`。
/// 禁止内联可避免将启动代码复制到常驻段。函数不得另行指定 `inline`。
#[proc_macro_attribute]
pub fn init(attr: TokenStream, item: TokenStream) -> TokenStream {
    finish(section::expand_fn(attr.into(), item.into(), &section::INIT))
}

/// 将启动期静态变量放入可写的 `.init.data` 段。
#[proc_macro_attribute]
pub fn init_data(attr: TokenStream, item: TokenStream) -> TokenStream {
    finish(section::expand_static(attr.into(), item.into(), &section::INIT_DATA))
}

/// 将启动期静态变量放入只读的 `.init.rodata` 段。
/// 静态变量必须只读。含内部可变性的值应使用 [`macro@init_data`]。
#[proc_macro_attribute]
pub fn init_rodata(attr: TokenStream, item: TokenStream) -> TokenStream {
    finish(section::expand_static(attr.into(), item.into(), &section::INIT_RODATA))
}
