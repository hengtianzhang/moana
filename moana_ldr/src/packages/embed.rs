//! Generate the startup package input sections collected by the linker script.

/// Link the built kernel image and application image into the loader.
///
/// The first path points to the CPIO `newc` kernel package, the second path points to the
/// application package.
/// Path expressions are parsed by `include_bytes!`. Each loader invokes it at most once.
///
/// ```text
/// moana_ldr::embed_boot_packages!(
///     concat!(env!("OUT_DIR"), "/kernel.pkg"),
///     concat!(env!("OUT_DIR"), "/app.pkg"),
/// );
/// ```
#[macro_export]
macro_rules! embed_boot_packages {
    ($kernel:expr, $app:expr $(,)?) => {
        #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
        const _: () = {
            #[used]
            #[unsafe(no_mangle)]
            #[unsafe(link_section = ".boot.pkg.kernel")]
            static __MOANA_LDR_KERNEL_PACKAGE: [u8; include_bytes!($kernel).len()] =
                *include_bytes!($kernel);

            #[used]
            #[unsafe(no_mangle)]
            #[unsafe(link_section = ".boot.pkg.app")]
            static __MOANA_LDR_APP_PACKAGE: [u8; include_bytes!($app).len()] =
                *include_bytes!($app);
        };
    };
}
