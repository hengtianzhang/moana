//! 用户程序入口、退出和 panic 回调与 `AArch64` 启动桥接。

#![feature(proc_macro_def_site)]

use proc_macro::{Span, TokenStream};
use proc_macro_crate::{FoundCrate, crate_name};
use quote::{format_ident, quote};
use syn::parse::Nothing;
use syn::{Error, ItemFn, ReturnType, Type, parse_macro_input};

/// 标记用户程序入口，可接受一个 `usize` 参数。
///
/// 返回类型须实现 `moana_std::Termination`。
/// 内置实现包括 `()`、`ExitCode`、`Result<T, ExitCode>` 和 `!`。
/// 入口返回后调用 `Termination::report` 取得退出状态。
/// 随后逆序执行 `.fini_array`，再调用 [`exit`] 标记的函数；
/// 未定义退出函数时携带退出码进入 panic。
///
/// 可选参数原样接收启动时的 x0，由应用解释；本宏不定义 `BootInfo`。
/// 初始 SP 必须 16 字节对齐，并提供足够的可写栈容纳 TLS 和运行时栈帧。
/// `_start` 固定从初始栈下方预留 TLS，不依赖初始 `TPIDR_EL0` 的值。
/// 预留后 SP 仍按 16 字节对齐；TLS 按镜像要求对齐，位于后续执行栈之外。
/// 模板复制、清零在不访问 TLS 的 Rust 函数中完成，返回汇编后才写入 TP。
/// 汇编入口写入 TP 后进入 Rust 运行时，TLS 就绪后执行 `.init_array` 和入口函数。
/// 此后线程保持 TP 不变，预留区域在线程停止访问 TLS 前持续有效。
/// 构造函数若使用 IPC，调用前须已完成内核绑定与用户态 IPC buffer 指针设置。
/// 本宏不从 x0 推导 IPC buffer 地址，也不自动配置线程的内核状态。
/// 每个程序实例只进入一次；普通线程由创建者准备独占 TLS 并配置 PC、SP、TP，
/// 全部就绪后再恢复线程，直接进入自己的入口。
///
/// 函数须为安全、非 async、无泛型的 Rust ABI 函数。
/// 二进制 crate 使用 `#![cfg_attr(not(test), no_main)]` 让测试框架生成入口。
/// `AArch64` 裸机用户态目标生成启动入口和用户函数桥接符号。
/// softfloat 目标生成供编译检查的占位入口和 panic handler。
/// 宿主构建使用标准库和供编译检查的占位入口。
/// 所有目标均检查函数签名。
#[proc_macro_attribute]
pub fn main(attr: TokenStream, input: TokenStream) -> TokenStream {
    let _ = parse_macro_input!(attr as Nothing);
    let f = parse_macro_input!(input as ItemFn);
    if f.sig.unsafety.is_some()
        || f.sig.asyncness.is_some()
        || !f.sig.generics.params.is_empty()
        || f.sig.generics.where_clause.is_some()
        || f.sig.inputs.len() > 1
    {
        return Error::new_spanned(
            &f.sig,
            "expected a safe, non-async, non-generic fn with zero or one usize argument",
        )
        .to_compile_error()
        .into();
    }
    let name = &f.sig.ident;
    let runtime = match crate_name("moana_std") {
        // 同包的可执行目标也会得到 Itself，入口仍须引用运行库。
        Ok(FoundCrate::Itself) => quote!(::moana_std),
        Ok(FoundCrate::Name(name)) => {
            let name = format_ident!("r#{name}");
            quote!(::#name)
        },
        Err(error) => return Error::new_spanned(name, error).to_compile_error().into(),
    };
    // 生成的绑定使用定义位置的卫生标识符，避免与调用方同名项冲突。
    let wrapper = format_ident!("__moana_entry_bridge", span = Span::def_site().into());
    let argument = format_ident!("argument", span = Span::def_site().into());
    let entry = format_ident!("entry", span = Span::def_site().into());
    let report = format_ident!("report", span = Span::def_site().into());
    let (parameters, arguments) = if f.sig.inputs.is_empty() {
        (quote!(), quote!())
    } else {
        (quote!(usize), quote!(#argument))
    };
    let user_target = quote!(all(target_arch = "aarch64", target_os = "none", target_abi = ""));
    quote! {
        #f

        #[cfg(#user_target)]
        ::core::arch::global_asm!(
            ".pushsection .text.entry, \"ax\"",
            ".global _start",
            ".type _start, %function",
            "_start:",
            "mov x29, #0",
            "mov x19, x0",
            "mov x0, sp",
            "bl {tls_base}",
            "mov sp, x0",
            "bl {prepare_tls}",
            "msr tpidr_el0, x0",
            "mov x0, x19",
            "b {start}",
            ".size _start, . - _start",
            ".popsection",
            tls_base = sym #runtime::__tls_base,
            prepare_tls = sym #runtime::__prepare_tls,
            start = sym #runtime::__start,
        );

        const _: () = {
            use #runtime::{ExitCode, Termination};

            #[cfg_attr(#user_target, unsafe(export_name = "__moana_user_main"))]
            fn #wrapper(#argument: usize) -> ExitCode {
                let _ = #argument;
                let #report = |#entry: fn(#parameters) -> _| Termination::report(#entry(#arguments));
                #report(#name)
            }

            const _: fn(usize) -> ExitCode = #wrapper;
        };

        #[cfg(not(any(#user_target, test)))]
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

/// 标记程序退出函数，签名为 `fn(i32) -> !`。
///
/// 入口返回并执行完 `.fini_array` 后调用此函数，参数为退出码。
/// 函数须自行决定通知管理者或停止线程。
/// 每个用户镜像最多定义一个，重复定义会在构建时报错。
/// 未定义时运行库携带退出码进入 panic，不自动销毁线程或回收资源。
/// 直接调用原函数不会补跑析构表；panic 不经过此退出流程。
///
/// 函数须为安全、非 async、无泛型的 Rust ABI 函数，原函数保持可调用。
/// 只有 `AArch64` 裸机用户态目标导出退出符号，其他目标仍检查函数签名。
#[proc_macro_attribute]
pub fn exit(attr: TokenStream, input: TokenStream) -> TokenStream {
    let f = match parse_handler(attr, input, "fn(i32) -> !") {
        Ok(f) => f,
        Err(error) => return error,
    };
    let name = &f.sig.ident;
    let wrapper = format_ident!("__moana_exit_bridge", span = Span::def_site().into());
    let code = format_ident!("code", span = Span::def_site().into());
    quote! {
        #f

        const _: fn(i32) -> ! = #name;

        #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = ""))]
        const _: () = {
            #[unsafe(export_name = "__moana_user_exit")]
            fn #wrapper(#code: i32) -> ! {
                (#name as fn(i32) -> !)(#code)
            }
        };
    }
    .into()
}

/// 标记 panic 处理函数，签名为 `fn(&PanicInfo<'_>) -> !`，使用 `core` 的 `PanicInfo`。
///
/// 覆盖运行库的默认弱符号，接收原始 panic 信息。
/// 未定义时跳转到未映射的零页，产生用户态取指故障。
/// 每个用户镜像最多定义一个，重复定义会在构建时报错。
/// panic 不执行析构表或退出回调；处理函数不得再次 panic，
/// 也不能假定 TLS、IPC buffer 或其他运行时状态已经就绪。
///
/// 函数须为安全、非 async、无泛型的 Rust ABI 函数，原函数保持可调用。
/// 只有 `AArch64` 裸机用户态目标导出处理符号，其他目标仍检查函数签名。
#[proc_macro_attribute]
pub fn panic(attr: TokenStream, input: TokenStream) -> TokenStream {
    let f = match parse_handler(attr, input, "fn(&PanicInfo<'_>) -> !") {
        Ok(f) => f,
        Err(error) => return error,
    };
    let name = &f.sig.ident;
    let wrapper = format_ident!("__moana_panic_bridge", span = Span::def_site().into());
    let info = format_ident!("info", span = Span::def_site().into());
    let info_type = format_ident!("PanicInfo", span = Span::def_site().into());
    quote! {
        #f

        const _: () = {
            use ::core::panic::PanicInfo as #info_type;

            const _: fn(&#info_type<'_>) -> ! = #name;

            #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = ""))]
            #[cold]
            #[unsafe(export_name = "__moana_user_panic")]
            fn #wrapper(#info: &#info_type<'_>) -> ! {
                (#name as fn(&#info_type<'_>) -> !)(#info)
            }
        };
    }
    .into()
}

/// 解析单参数且不返回的用户处理函数，参数类型由展开后的函数指针检查。
fn parse_handler(
    attr: TokenStream,
    input: TokenStream,
    signature: &str,
) -> Result<ItemFn, TokenStream> {
    syn::parse::<Nothing>(attr).map_err(|error| TokenStream::from(error.to_compile_error()))?;
    let f =
        syn::parse::<ItemFn>(input).map_err(|error| TokenStream::from(error.to_compile_error()))?;
    if f.sig.unsafety.is_some()
        || f.sig.asyncness.is_some()
        || !f.sig.generics.params.is_empty()
        || f.sig.generics.where_clause.is_some()
        || f.sig.inputs.len() != 1
        || !matches!(&f.sig.output, ReturnType::Type(_, ty) if matches!(**ty, Type::Never(_)))
    {
        return Err(Error::new_spanned(
            &f.sig,
            format!("expected a safe, non-async, non-generic {signature}"),
        )
        .to_compile_error()
        .into());
    }
    Ok(f)
}
