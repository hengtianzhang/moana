//! 加载器入口汇编注入与 `LdrConfig` 泛型入口绑定。

#![feature(proc_macro_def_site)]

use proc_macro::{Span as ProcSpan, TokenStream};
use proc_macro_crate::{FoundCrate, crate_name};
use proc_macro2::{Ident, Span, TokenStream as TokenStream2};
use quote::quote;
use syn::parse::Nothing;
use syn::{Error, Fields, ItemStruct, parse2};

/// 标记实现 `LdrConfig` 的单元结构体，生成加载器启动入口并绑定泛型配置。
///
/// 展开后保留原结构体，仅要求其为无泛型、无 `where` 子句的单元结构体（例如
/// `struct Loader;`），并在所有目标上检查其已实现 `LdrConfig`。仅在 `AArch64` 裸机
/// `softfloat` 目标注入 `.head.text.entry` 中的 `_head` 入口，直接跳转到
/// `moana_ldr::__entry::<Self>`，并为 `CPU_MAP` 中的每个启动核分配栈槽。
/// 同时生成使用此板型的 Rust panic 和 `__print` 入口。
///
/// 每个加载器镜像最多标注一个结构体，重复定义会在链接阶段因 `_head` 符号冲突报错。
#[proc_macro_attribute]
pub fn runtime_ldr(attr: TokenStream, input: TokenStream) -> TokenStream {
    expand(attr.into(), input.into()).unwrap_or_else(Error::into_compile_error).into()
}

/// 生成入口汇编与 `LdrConfig` 约束检查。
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
    let check = Ident::new("check", def_site);
    let config = Ident::new("config", def_site);
    let ty = Ident::new("T", def_site);
    let nr_cpus = quote!(<#ident as #config::LdrConfig>::CPU_MAP.len());

    Ok(quote! {
        #s

        const _: () = {
            use #runtime::config as #config;

            const _: fn() = || {
                fn #check<#ty: #config::LdrConfig>() {}
                #check::<#ident>();
            };

            #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
            #[unsafe(no_mangle)]
            static mut __MOANA_LDR_BOOT_STACKS: [#runtime::__BootStack; #nr_cpus] = {
                use #runtime::__BootStack as #boot_stack;

                assert!(#nr_cpus != 0, "loader CPU map must contain the boot CPU");
                [const { #boot_stack::ZERO }; #nr_cpus]
            };
        };

        #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
        const _: () = {
            use ::core::fmt::Arguments;

            #[unsafe(no_mangle)]
            unsafe extern "Rust" fn __print(args: Arguments<'_>) {
                // SAFETY: 此入口与启动入口绑定同一板型，调用方保证串口初始化及映射。
                unsafe { #runtime::__print_for::<#ident>(args) };
            }
        };

        #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat", not(test)))]
        const _: () = {
            use ::core::panic::PanicInfo;

            #[panic_handler]
            fn panic_handler(info: &PanicInfo<'_>) -> ! {
                // SAFETY: 启动入口先初始化同一板型的串口，随后 Rust panic 才向串口输出。
                unsafe { #runtime::__panic::<#ident>(info) }
            }
        };

        #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
        ::core::arch::global_asm!(
            ".pushsection \".head.text.entry\",\"ax\"",
            ".global _head",
            "_head:",
            "b {entry}",
            ".popsection",
            entry = sym #runtime::__entry::<#ident>,
        );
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
