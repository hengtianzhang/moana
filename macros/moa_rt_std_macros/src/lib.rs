//! User program entry, exit, and panic callbacks interfaced with the `AArch64` startup bridge.

#![feature(proc_macro_def_site)]

use proc_macro::{Span, TokenStream};
use proc_macro_crate::{FoundCrate, crate_name};
use quote::{format_ident, quote};
use syn::parse::Nothing;
use syn::{Error, ItemFn, ReturnType, Type, parse_macro_input};

/// Mark the user program entry point with no parameters.
///
/// The function must be a safe, non-async, generic-free Rust ABI function.
/// The return type must implement `moana_std::Termination`, for example `()`, `ExitCode`,
/// `Result<T, ExitCode>` or `!`. See [`exit`] for conventions on normal return handling.
///
/// The initial SP must be 16-byte aligned, and the writable space below must be large enough to
/// hold TLS, alignment padding, and the runtime stack. `_start` initializes TLS below the initial
/// SP, saves the boot arguments in `x0` after installing TP, then sequentially executes
/// `.init_array` and the user entry point. The application can read the parameters via
/// `moana_std::boot::bootarg`. TLS region must remain valid during thread usage, and TP must be
/// preserved. The constructor must ensure that the kernel binding and user space pointer are both
/// configured before using the IPC buffer. Each program instance executes the constructor table
/// once. Regular threads directly enter their entry point.
///
/// Binary crate uses `#![cfg_attr(not(test), no_main)]` to let the test framework generate an entry
/// point.
/// Generate a boot entry for `aarch64-unknown-none`. Other targets still verify signatures. Regular
/// builds generate a stub entry, while host tests use the test framework's entry point.
#[proc_macro_attribute]
pub fn main(attr: TokenStream, input: TokenStream) -> TokenStream {
    let _ = parse_macro_input!(attr as Nothing);
    let f = parse_macro_input!(input as ItemFn);
    if f.sig.unsafety.is_some()
        || f.sig.asyncness.is_some()
        || !f.sig.generics.params.is_empty()
        || f.sig.generics.where_clause.is_some()
        || !f.sig.inputs.is_empty()
    {
        return Error::new_spanned(
            &f.sig,
            "expected a safe, non-async, non-generic fn without arguments",
        )
        .to_compile_error()
        .into();
    }
    let name = &f.sig.ident;
    let runtime = match crate_name("moana_std") {
        // The executable target within the same package also receives Itself, and the entry point
        // must still reference the runtime library.
        Ok(FoundCrate::Itself) => quote!(::moana_std),
        Ok(FoundCrate::Name(name)) => {
            let name = format_ident!("r#{name}");
            quote!(::#name)
        },
        Err(error) => return Error::new_spanned(name, error).to_compile_error().into(),
    };
    // The generated bindings use hygiene identifiers based on definition location to avoid
    // conflicts with similarly named items from the caller.
    let wrapper = format_ident!("__moana_entry_bridge", span = Span::def_site().into());
    let entry = format_ident!("entry", span = Span::def_site().into());
    let report = format_ident!("report", span = Span::def_site().into());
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
            fn #wrapper() -> ExitCode {
                let #report = |#entry: fn() -> _| Termination::report(#entry());
                #report(#name)
            }

            const _: fn() -> ExitCode = #wrapper;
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

/// Mark the program exit function with signature `fn(i32) -> !`.
///
/// After normal return from entry, the runtime calls `Termination::report` to obtain the exit code,
/// reverses execution of `.fini_array`, and then passes the exit code to this function. The
/// destructor table executes only explicitly registered callbacks. Thread termination and resource
/// cleanup are arranged by the application. At most one is defined per user image. Duplicate
/// definitions will cause a build error. When the runtime library carries an exit code into panic
/// due to undefined behavior. Direct invocation of the original function does not trigger
/// destructor table padding. Panic does not go through this exit path.
///
/// The function must be a safe, non-async, generic-free Rust ABI function. The original function
/// must remain callable. Only exports exit symbols for `AArch64` bare-metal user-space targets. All
/// other targets still verify function signatures.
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

        const _: () = {
            #[cfg_attr(
                all(target_arch = "aarch64", target_os = "none", target_abi = ""),
                unsafe(export_name = "__moana_user_exit")
            )]
            fn #wrapper(#code: i32) -> ! {
                (#name as fn(i32) -> !)(#code)
            }
        };
    }
    .into()
}

/// Mark the panic handler with signature `fn(&PanicInfo<'_>) -> !` using `PanicInfo` from `core`.
///
/// Receive raw panic information. The default handler jumps to virtual address `0x0de0`. The zero
/// page must remain unmapped in the address space used by the default handler to enable the kernel
/// to report fetch faults.
/// At most one is defined per user image. Duplicate definitions will cause a build error.
/// Panics do not execute destructors or exit callbacks. Handlers must not panic again and must not
/// assume TLS, IPC buffer, or other runtime state is ready.
///
/// The function must be a safe, non-async, generic-free Rust ABI function. The original function
/// must remain callable. Only the `AArch64` bare metal user space target exports symbol handling.
/// All other targets still verify function signatures.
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

            #[cold]
            #[cfg_attr(
                all(target_arch = "aarch64", target_os = "none", target_abi = ""),
                unsafe(export_name = "__moana_user_panic")
            )]
            fn #wrapper(#info: &#info_type<'_>) -> ! {
                (#name as fn(&#info_type<'_>) -> !)(#info)
            }
        };
    }
    .into()
}

/// Parse a user handler function with a single parameter and no return value, with parameter type
/// verified by the expanded function pointer.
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
