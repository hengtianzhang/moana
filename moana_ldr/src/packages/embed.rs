//! 生成链接脚本收集的启动包输入节。

/// 把构建产出的内核包和应用包链接进加载器。
///
/// 第一个路径指向 CPIO `newc` 内核包，第二个路径指向应用包。
/// 路径表达式由 `include_bytes!` 解析。每个加载器镜像至多调用一次。
///
/// ```rust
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
