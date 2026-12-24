//! Macros for segment tags of functions and static variables.
//!
//! Section attributes are only valid for the `AArch64` bare metal `softfloat` target. The linker
//! script must collect the corresponding input sections and adhere to the lifetime requirements of
//! the startup section.

mod section;

use proc_macro::TokenStream;
use syn::Error;

fn finish(result: syn::Result<proc_macro2::TokenStream>) -> TokenStream {
    result.unwrap_or_else(Error::into_compile_error).into()
}

/// Mark functions as naked functions on the `AArch64` bare metal `softfloat` target. The function
/// body on this target must contain exactly one `naked_asm!` call.
#[proc_macro_attribute]
pub fn naked(attr: TokenStream, item: TokenStream) -> TokenStream {
    finish(section::expand_naked(attr.into(), item.into()))
}

/// Place the function in `.head.text` for invocation by code executed before the MMU is enabled.
/// Public functions must be declared as `unsafe`. The caller must ensure that the MMU is disabled
/// when accessing this segment.
#[proc_macro_attribute]
pub fn head(attr: TokenStream, item: TokenStream) -> TokenStream {
    finish(section::expand_fn(attr.into(), item.into(), &section::HEAD))
}

/// Place the kernel exception vector table into `.trap.head`, at the start of the resident code.
/// Functions are allowed only with private or restricted visibility.
#[proc_macro_attribute]
pub fn trap_head(attr: TokenStream, item: TokenStream) -> TokenStream {
    finish(section::expand_fn(attr.into(), item.into(), &section::TRAP_HEAD))
}

/// Place the exception handler in `.trap.text`. Compatible with `#[moa_sec_macros::naked]`.
/// Functions are allowed only with private or restricted visibility.
#[proc_macro_attribute]
pub fn trap(attr: TokenStream, item: TokenStream) -> TokenStream {
    finish(section::expand_fn(attr.into(), item.into(), &section::TRAP))
}

/// Put the startup function into `.init.text` and add `#[inline(never)]`. Disallowing inlining
/// avoids copying startup code into the resident segment. Functions must not be
/// explicitly marked `inline`.
#[proc_macro_attribute]
pub fn init(attr: TokenStream, item: TokenStream) -> TokenStream {
    finish(section::expand_fn(attr.into(), item.into(), &section::INIT))
}

/// Place startup period static variables into the writable `.init.data` section.
#[proc_macro_attribute]
pub fn init_data(attr: TokenStream, item: TokenStream) -> TokenStream {
    finish(section::expand_static(attr.into(), item.into(), &section::INIT_DATA))
}

/// Place startup period static variables into the read-only `.init.rodata` section. Static
/// variables must be read-only. Values with internal mutability should use [`macro@init_data`].
#[proc_macro_attribute]
pub fn init_rodata(attr: TokenStream, item: TokenStream) -> TokenStream {
    finish(section::expand_static(attr.into(), item.into(), &section::INIT_RODATA))
}
