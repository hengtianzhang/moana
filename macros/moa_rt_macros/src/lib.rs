//! 内核板型与运行时入口绑定。

#![feature(proc_macro_def_site)]

use proc_macro::{Span, TokenStream};
use proc_macro_crate::{FoundCrate, crate_name};
use quote::{format_ident, quote};
use syn::parse::Nothing;
use syn::{Error, Fields, ItemStruct, parse_macro_input};

/// 在内核镜像中标记实现 `KernelConfig` 的无泛型单元结构体。
/// 每个镜像标注一次，在 `AArch64` 裸机 `softfloat` 目标上生成汇编入口 `_head`，
/// 保留加载器传入的 `x0` 并直接跳到内核汇编入口。非测试构建同时生成 panic 入口。
#[proc_macro_attribute]
pub fn runtime(attr: TokenStream, input: TokenStream) -> TokenStream {
    let _ = parse_macro_input!(attr as Nothing);
    let board = parse_macro_input!(input as ItemStruct);
    if !matches!(board.fields, Fields::Unit)
        || !board.generics.params.is_empty()
        || board.generics.where_clause.is_some()
    {
        return Error::new_spanned(
            &board,
            "expected a non-generic unit struct (e.g. `struct Board;`)",
        )
        .into_compile_error()
        .into();
    }

    let name = &board.ident;
    let runtime = match crate_name("moana") {
        Ok(FoundCrate::Itself) => quote!(::moana),
        Ok(FoundCrate::Name(name)) => {
            let name = format_ident!("r#{name}");
            quote!(::#name)
        },
        Err(error) => return Error::new_spanned(name, error).into_compile_error().into(),
    };
    let config = format_ident!("config", span = Span::def_site().into());
    quote! {
        #board

        const _: () = {
            use #runtime::config as #config;

            const fn assert_config<C: #config::KernelConfig>() {}
            assert_config::<#name>();
        };

        #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
        ::core::arch::global_asm!(
            ".pushsection \".head.text.entry\", \"ax\"",
            ".global _head",
            ".type _head, %function",
            "_head:",
            "b {entry}",
            ".size _head, . - _head",
            ".popsection",
            entry = sym #runtime::__entry::<#name>,
        );

        #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat", not(test)))]
        const _: () = {
            use ::core::panic::PanicInfo;

            #[cold]
            #[inline(never)]
            #[panic_handler]
            fn panic_handler(_: &PanicInfo<'_>) -> ! {
                #runtime::__halt()
            }
        };
    }
    .into()
}
