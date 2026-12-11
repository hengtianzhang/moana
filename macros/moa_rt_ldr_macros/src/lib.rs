//! 加载器入口汇编注入与 `LoaderConfig` 泛型入口绑定。

#![feature(proc_macro_def_site)]

use proc_macro::{Span as ProcSpan, TokenStream};
use proc_macro_crate::{FoundCrate, crate_name};
use proc_macro2::{Ident, Span, TokenStream as TokenStream2};
use quote::quote;
use syn::parse::Nothing;
use syn::{Error, Fields, ItemStruct, parse2};

/// 标记实现 `LoaderConfig` 的单元结构体，生成加载器启动入口并绑定泛型配置。
///
/// 展开后保留原结构体，要求其为无泛型、无 `where` 子句的单元结构体。
/// 在所有目标上检查该类型已实现 `LoaderConfig` 并校验板型配置。
/// 仅在 `AArch64` 裸机 `softfloat` 目标注入启动代码，
/// 在 `.head.text.entry` 定义 `_head` 并直接跳转到 `moana_ldr::__entry::<Self>`。
/// 此目标还会为 `CPU_MAP` 中的每个启动核分配栈槽，
/// 并生成使用此板型的 Rust panic 和 `__print` 入口。
///
/// 二进制 crate 使用 `#![cfg_attr(not(test), no_main)]`。
/// 其他目标的普通构建使用占位入口，宿主测试入口由 Rust 生成。
///
/// 每个加载器镜像最多标注一个结构体，重复定义会在链接阶段因 `_head` 符号冲突报错。
#[proc_macro_attribute]
pub fn runtime_ldr(attr: TokenStream, input: TokenStream) -> TokenStream {
    expand(attr.into(), input.into()).unwrap_or_else(Error::into_compile_error).into()
}

/// 生成入口汇编与 `LoaderConfig` 约束检查。
fn expand(attr: TokenStream2, input: TokenStream2) -> syn::Result<TokenStream2> {
    let s = parse_unit_struct(attr, input)?;

    let ident = &s.ident;
    let runtime = match crate_name("moana_ldr").map_err(|error| Error::new_spanned(ident, error))? {
        // 同包的可执行目标也会得到 Itself，入口仍须引用运行库。
        FoundCrate::Itself => quote!(::moana_ldr),
        FoundCrate::Name(name) => {
            let name = Ident::new_raw(&name, Span::call_site());
            quote!(::#name)
        },
    };
    let def_site: Span = ProcSpan::def_site().into();
    let boot_stack = Ident::new("BootStack", def_site);
    let config = Ident::new("config", def_site);
    let nr_cpus = quote!(<#ident as #config::LoaderConfig>::CPU_MAP.len());
    let loader_target =
        quote!(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"));

    Ok(quote! {
        #s

        const _: () = {
            use #runtime::config as #config;

            const _: () = #config::__validate::<#ident>();

            #[cfg(#loader_target)]
            #[unsafe(no_mangle)]
            static mut __MOANA_LDR_BOOT_STACKS: [#runtime::__BootStack; #nr_cpus] = {
                use #runtime::__BootStack as #boot_stack;

                [const { #boot_stack::ZERO }; #nr_cpus]
            };
        };

        #[cfg(#loader_target)]
        const _: () = {
            use ::core::fmt::Arguments;

            #[unsafe(no_mangle)]
            unsafe extern "Rust" fn __print(args: &Arguments<'_>) {
                // SAFETY: 此入口与启动入口绑定同一板型，调用方保证串口初始化及映射。
                unsafe { #runtime::__print_for::<#ident>(args) };
            }
        };

        #[cfg(all(#loader_target, not(test)))]
        const _: () = {
            use ::core::panic::PanicInfo;

            #[cold]
            #[panic_handler]
            fn panic_handler(info: &PanicInfo<'_>) -> ! {
                // SAFETY: 启动入口先初始化同一板型的串口，随后 Rust panic 才向串口输出。
                unsafe { #runtime::__panic::<#ident>(info) }
            }
        };

        #[cfg(#loader_target)]
        ::core::arch::global_asm!(
            ".pushsection \".head.text.entry\",\"ax\"",
            ".global _head",
            "_head:",
            "b {entry}",
            ".popsection",
            entry = sym #runtime::__entry::<#ident>,
        );

        #[cfg(not(any(#loader_target, test)))]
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
    })
}

/// 解析属性参数与目标结构体，校验其为非泛型单元结构体。
fn parse_unit_struct(attr: TokenStream2, input: TokenStream2) -> syn::Result<ItemStruct> {
    parse2::<Nothing>(attr)?;
    let s = parse2::<ItemStruct>(input)?;
    if !s.generics.params.is_empty()
        || s.generics.where_clause.is_some()
        || !matches!(s.fields, Fields::Unit)
    {
        return Err(Error::new_spanned(
            &s,
            "expected a non-generic unit struct (e.g. `struct Loader;`)",
        ));
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use proc_macro2::TokenStream as TokenStream2;
    use quote::{ToTokens, quote};
    use syn::{ItemStruct, parse_quote};

    use super::parse_unit_struct;

    #[test]
    fn rejects_non_unit_or_generic_structs() {
        let tuple: ItemStruct = parse_quote!(
            struct Bad(u8);
        );
        assert!(parse_unit_struct(TokenStream2::new(), tuple.into_token_stream()).is_err());

        let generic: ItemStruct = parse_quote!(
            struct Bad<T>;
        );
        assert!(parse_unit_struct(TokenStream2::new(), generic.into_token_stream()).is_err());

        let unit: ItemStruct = parse_quote!(
            struct Loader;
        );
        assert!(parse_unit_struct(TokenStream2::new(), unit.into_token_stream()).is_ok());

        assert!(
            parse_unit_struct(
                quote!(extra),
                quote!(
                    struct Loader;
                )
            )
            .is_err()
        );
    }
}
