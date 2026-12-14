//! 内核板型与运行时入口绑定。

#![feature(proc_macro_def_site)]

use proc_macro::{Span, TokenStream};
use proc_macro_crate::{FoundCrate, crate_name};
use quote::{format_ident, quote};
use syn::parse::Nothing;
use syn::{Error, Fields, ItemStruct, parse_macro_input};

/// 标记实现 `KernelConfig` 的无泛型单元结构体，并在编译期校验板型配置。
///
/// 每个内核镜像标注一次。
/// `aarch64-unknown-none-softfloat` 使用启动入口 `_head` 和恢复入口 `__resume`。
/// 启动入口保留加载器传入的 `x0`。
/// 该目标的普通构建还生成停机用的 panic handler。
///
/// 二进制 crate 使用 `#![cfg_attr(not(test), no_main)]`。
/// 其他目标的普通构建使用占位入口，宿主测试入口由 Rust 生成。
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
    let kernel_target =
        quote!(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"));
    quote! {
        #board

        const _: () = {
            use #runtime::config as #config;

            #config::__validate::<#name>()
        };

        #[cfg(all(#kernel_target, not(test)))]
        const _: () = {
            use ::core::panic::PanicInfo;

            #[cold]
            #[panic_handler]
            fn panic_handler(_: &PanicInfo<'_>) -> ! {
                #runtime::__halt()
            }
        };

        #[cfg(#kernel_target)]
        ::core::arch::global_asm!(
            ".pushsection \".head.text.entry\", \"ax\"",
            ".global _head",
            ".type _head, %function",
            "_head:",
            "b {entry}",
            ".size _head, . - _head",
            ".popsection",
            ".pushsection \".text.__resume\", \"ax\"",
            ".global __resume",
            ".type __resume, %function",
            "__resume:",
            "b {resume}",
            ".size __resume, . - __resume",
            ".popsection",
            entry = sym #runtime::__entry::<#name>,
            resume = sym #runtime::__resume::<#name>,
        );

        #[cfg(not(any(#kernel_target, test)))]
        const _: () = {
            #[cfg(not(target_os = "none"))]
            extern crate std as _;

            use ::core::hint::spin_loop;

            #[cfg_attr(target_os = "none", unsafe(export_name = "_start"))]
            #[cfg_attr(not(target_os = "none"), unsafe(export_name = "main"))]
            fn halt() -> ! {
                loop {
                    spin_loop();
                }
            }

            #[cfg(target_os = "none")]
            #[panic_handler]
            fn panic_handler(_: &::core::panic::PanicInfo<'_>) -> ! {
                halt()
            }
        };
    }
    .into()
}
