//! 函数与静态变量的段属性展开。

use proc_macro2::TokenStream;
use quote::{ToTokens, quote};
use syn::parse::Nothing;
use syn::{
    Attribute, Error, ItemFn, ItemStatic, StaticMutability, Visibility, parse_quote, parse2,
};

enum PublicVisibility {
    Allowed,
    UnsafeOnly,
    Forbidden,
}

/// 函数段标记宏的展开规格。
pub(crate) struct FnSection {
    /// 诊断信息中使用的宏名。
    macro_name: &'static str,
    /// 目标段名。
    section: &'static str,
    /// 是否强制 `inline(never)`，保证唯一外联实体落在目标段。
    inline_never: bool,
    /// 对裸 `pub` 函数的限制。
    public_visibility: PublicVisibility,
}

pub(crate) const HEAD: FnSection = FnSection {
    macro_name: "head",
    section: ".head.text",
    inline_never: false,
    public_visibility: PublicVisibility::UnsafeOnly,
};

pub(crate) const TRAP_HEAD: FnSection = FnSection {
    macro_name: "trap_head",
    section: ".trap.head",
    inline_never: false,
    public_visibility: PublicVisibility::Forbidden,
};

pub(crate) const TRAP: FnSection = FnSection {
    macro_name: "trap",
    section: ".trap.text",
    inline_never: false,
    public_visibility: PublicVisibility::Forbidden,
};

pub(crate) const INIT: FnSection = FnSection {
    macro_name: "init",
    section: ".init.text",
    inline_never: true,
    public_visibility: PublicVisibility::Allowed,
};

/// 静态变量段标记宏的展开规格。
pub(crate) struct StaticSection {
    /// 诊断信息中使用的宏名。
    macro_name: &'static str,
    /// 目标段名。
    section: &'static str,
    /// 是否拒绝 `static mut`。
    forbid_mut: bool,
}

pub(crate) const INIT_DATA: StaticSection =
    StaticSection { macro_name: "init_data", section: ".init.data", forbid_mut: false };

pub(crate) const INIT_RODATA: StaticSection =
    StaticSection { macro_name: "init_rodata", section: ".init.rodata", forbid_mut: true };

fn softfloat_attr(attrs: &TokenStream) -> Attribute {
    parse_quote! {
        #[cfg_attr(
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"),
            #attrs
        )]
    }
}

/// `inline_never` 同时禁止内联，保证外联实体落在目标段。
fn section_attr(section: &str, inline_never: bool) -> Attribute {
    let inline = inline_never.then(|| quote!(inline(never),));
    softfloat_attr(&quote!(#inline unsafe(link_section = #section)))
}

fn check_visibility(func: &ItemFn, spec: &FnSection) -> syn::Result<()> {
    let Visibility::Public(token) = &func.vis else { return Ok(()) };
    let requirement = match spec.public_visibility {
        PublicVisibility::Allowed => return Ok(()),
        PublicVisibility::UnsafeOnly if func.sig.unsafety.is_some() => return Ok(()),
        PublicVisibility::UnsafeOnly => "requires pub functions to be unsafe",
        PublicVisibility::Forbidden => "is not allowed on pub functions",
    };
    Err(Error::new_spanned(token, format!("#[{}] {requirement}", spec.macro_name)))
}

/// 拒绝手写的 `inline` 属性：宏已强制 `inline(never)`，两者同时出现只会在裸机目标上冲突。
fn reject_inline(attrs: &[Attribute], macro_name: &str) -> syn::Result<()> {
    match attrs.iter().find(|attr| attr.path().is_ident("inline")) {
        Some(attr) => Err(Error::new_spanned(
            attr,
            format!("#[{macro_name}] already forces #[inline(never)]; remove this attribute"),
        )),
        None => Ok(()),
    }
}

/// 为函数添加目标侧裸函数属性。
pub(crate) fn expand_naked(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    parse2::<Nothing>(attr)?;
    let mut func = parse2::<ItemFn>(item)?;
    func.attrs.push(softfloat_attr(&quote!(unsafe(naked))));
    Ok(func.into_token_stream())
}

/// 展开不带参数的函数段标记宏。
pub(crate) fn expand_fn(
    attr: TokenStream,
    item: TokenStream,
    spec: &FnSection,
) -> syn::Result<TokenStream> {
    parse2::<Nothing>(attr)?;
    let mut func = parse2::<ItemFn>(item)?;
    check_visibility(&func, spec)?;
    if spec.inline_never {
        reject_inline(&func.attrs, spec.macro_name)?;
    }
    func.attrs.push(section_attr(spec.section, spec.inline_never));
    Ok(func.into_token_stream())
}

/// 展开不带参数的静态变量段标记宏。
pub(crate) fn expand_static(
    attr: TokenStream,
    item: TokenStream,
    spec: &StaticSection,
) -> syn::Result<TokenStream> {
    parse2::<Nothing>(attr)?;
    let mut st = parse2::<ItemStatic>(item)?;
    if spec.forbid_mut
        && let StaticMutability::Mut(token) = &st.mutability
    {
        return Err(Error::new_spanned(
            token,
            format!(
                "#[{}] does not accept `static mut`; use #[init_data] for writable statics",
                spec.macro_name
            ),
        ));
    }
    st.attrs.push(section_attr(spec.section, false));
    Ok(st.into_token_stream())
}

#[cfg(test)]
mod tests {
    use proc_macro2::TokenStream;
    use quote::{ToTokens, quote};
    use syn::{ItemFn, ItemStatic, parse2};

    use super::{
        FnSection, HEAD, INIT, INIT_DATA, INIT_RODATA, TRAP, TRAP_HEAD, expand_fn, expand_static,
    };

    /// 去除空白后的 token 文本，避免依赖 `proc_macro2` 的空格输出格式。
    fn compact(tokens: impl ToTokens) -> String {
        tokens.to_token_stream().to_string().split_whitespace().collect()
    }

    /// 以字面文本给出的期望段属性，与 [`compact`] 的输出格式一致。
    fn section_attr(section: &str, inline_never: bool) -> String {
        let inline = if inline_never { "inline(never)," } else { "" };
        format!(
            "#[cfg_attr(all(target_arch=\"aarch64\",target_os=\"none\",target_abi=\"softfloat\"),\
             {inline}unsafe(link_section=\"{section}\"))]"
        )
    }

    fn fn_attrs(spec: &FnSection, item: TokenStream) -> Vec<String> {
        let output = expand_fn(TokenStream::new(), item, spec).unwrap();
        parse2::<ItemFn>(output).unwrap().attrs.iter().map(compact).collect()
    }

    fn fn_error(spec: &FnSection, attr: TokenStream, item: TokenStream) -> String {
        expand_fn(attr, item, spec).unwrap_err().to_string()
    }

    #[test]
    fn head_places_function_without_forcing_inline() {
        let attrs = fn_attrs(
            &HEAD,
            quote!(
                #[inline]
                extern "C" fn entry() {}
            ),
        );
        assert_eq!(attrs, [compact(quote!(#[inline])), section_attr(".head.text", false)]);
    }

    #[test]
    fn trap_sections_preserve_naked_without_adding_inline() {
        for (spec, section) in [(&TRAP_HEAD, ".trap.head"), (&TRAP, ".trap.text")] {
            let attrs = fn_attrs(
                spec,
                quote!(
                    #[unsafe(naked)]
                    unsafe extern "C" fn entry() -> ! {
                        core::arch::naked_asm!("eret")
                    }
                ),
            );
            assert_eq!(attrs, [compact(quote!(#[unsafe(naked)])), section_attr(section, false)]);
        }
    }

    #[test]
    fn init_forces_inline_never() {
        assert_eq!(
            fn_attrs(
                &INIT,
                quote!(
                    fn setup() {}
                )
            ),
            [section_attr(".init.text", true)]
        );
    }

    #[test]
    fn head_and_trap_restrict_public_functions() {
        for spec in [&HEAD, &TRAP_HEAD, &TRAP] {
            let error = fn_error(
                spec,
                TokenStream::new(),
                quote!(
                    pub fn f() {}
                ),
            );
            assert!(error.contains("pub functions"), "{error}");
            fn_attrs(
                spec,
                quote!(
                    pub(crate) fn f() {}
                ),
            );
        }
        fn_attrs(
            &HEAD,
            quote!(
                pub unsafe extern "C" fn entry() {}
            ),
        );
        for spec in [&TRAP_HEAD, &TRAP] {
            let error = fn_error(
                spec,
                TokenStream::new(),
                quote!(
                    pub unsafe extern "C" fn handler() {}
                ),
            );
            assert!(error.contains("is not allowed on pub functions"), "{error}");
        }
        fn_attrs(
            &INIT,
            quote!(
                pub fn f() {}
            ),
        );
    }

    #[test]
    fn init_rejects_existing_inline() {
        let error = fn_error(
            &INIT,
            TokenStream::new(),
            quote!(
                #[inline(always)]
                fn f() {}
            ),
        );
        assert!(error.contains("already forces #[inline(never)]"), "{error}");
    }

    #[test]
    fn function_macros_reject_arguments() {
        for spec in [&HEAD, &TRAP_HEAD, &TRAP, &INIT] {
            fn_error(
                spec,
                quote!(arg),
                quote!(
                    fn f() {}
                ),
            );
        }
    }

    #[test]
    fn static_macros_place_statics() {
        let output = expand_static(
            TokenStream::new(),
            quote!(
                static mut X: u8 = 0;
            ),
            &INIT_DATA,
        );
        let st = parse2::<ItemStatic>(output.unwrap()).unwrap();
        assert_eq!(compact(&st.attrs[0]), section_attr(".init.data", false));

        let output = expand_static(
            TokenStream::new(),
            quote!(
                pub static X: u8 = 0;
            ),
            &INIT_RODATA,
        );
        let st = parse2::<ItemStatic>(output.unwrap()).unwrap();
        assert_eq!(compact(&st.attrs[0]), section_attr(".init.rodata", false));
    }

    #[test]
    fn init_rodata_rejects_static_mut() {
        let output = expand_static(
            TokenStream::new(),
            quote!(
                static mut X: u8 = 0;
            ),
            &INIT_RODATA,
        );
        let error = output.unwrap_err().to_string();
        assert!(error.contains("does not accept `static mut`"), "{error}");
    }

    #[test]
    fn static_macros_reject_arguments() {
        for spec in [&INIT_DATA, &INIT_RODATA] {
            expand_static(
                quote!(arg),
                quote!(
                    static X: u8 = 0;
                ),
                spec,
            )
            .unwrap_err();
        }
    }
}
