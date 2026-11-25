//! 根据链接符号借用加载器镜像里的启动包。

/// 借用加载器镜像内的两个启动包。
#[derive(Debug)]
pub(crate) struct BootPackages {
    /// 包含内核和首个用户任务映像的 CPIO 归档。
    pub(crate) kernel: &'static [u8],
    /// 由首个用户任务解释的应用包字节。
    pub(crate) app: &'static [u8],
}

impl BootPackages {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            pub(crate) fn from_linker() -> Self {
                use core::slice;

                unsafe extern "C" {
                    static __kernel_pkg_start: u8;
                    static __kernel_pkg_end: u8;
                    static __app_pkg_start: u8;
                    static __app_pkg_end: u8;
                }

                unsafe fn package_bytes(start: *const u8, end: *const u8) -> &'static [u8] {
                    let len = end.addr().checked_sub(start.addr()).expect("invalid boot package bounds");
                    if len == 0 {
                        return &[];
                    }
                    assert!(isize::try_from(len).is_ok(), "boot package exceeds maximum slice length");
                    // SAFETY: 调用方保证整个范围属于镜像中的一个只读字节数组。
                    unsafe { slice::from_raw_parts(start, len) }
                }

                // SAFETY: 链接脚本保证包的字节范围，且进入 Rust 前已加载这两个包。
                unsafe {
                    Self {
                        kernel: package_bytes(&raw const __kernel_pkg_start, &raw const __kernel_pkg_end),
                        app: package_bytes(&raw const __app_pkg_start, &raw const __app_pkg_end),
                    }
                }
            }
        }
        _ => {
            pub(crate) const fn from_linker() -> Self {
                Self { kernel: &[], app: &[] }
            }
        }
    }
}
