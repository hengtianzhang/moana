//! 根据链接符号取得启动包，并校验供装载使用的布局。

use core::ptr;

use moa_boot::PAGE_SIZE;
use moa_uapi::PhysRange;

use super::load::PreparedPackages;
use super::memory;
use crate::config::LoaderConfig;
use crate::mmap::phys_ranges;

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

    /// 校验所有核的启动包和装载布局，再把应用包写入共享区。
    /// # Safety
    /// 静态配置须如实描述本次启动可写的物理内存及其恒等映射。
    /// 源包须位于 `loader` 区间内，调用期间须独占应用包的目标区间。
    /// 主核的启动信息由加载器独占至所有从核交接完成。
    pub(crate) unsafe fn prepare<'a, C: LoaderConfig>(
        &'a self,
        primary: usize,
        loader: &'a PhysRange,
        tables: &'a PhysRange,
    ) -> PreparedPackages<'a> {
        let app_range = memory::app_range::<C>(self.app.len() as u64, loader, PAGE_SIZE);
        // SAFETY: 主核在交接任何内核之前独占各核已配置的私有 RAM。
        let packages =
            unsafe { PreparedPackages::new::<C>(primary, self.kernel, app_range, loader, tables) };
        if !self.app.is_empty() {
            // SAFETY: 校验已确认目标区域在共享 RAM 内，恒等映射且与加载器镜像分开。
            unsafe {
                ptr::copy_nonoverlapping(
                    self.app.as_ptr(),
                    app_range.start.value() as *mut u8,
                    self.app.len(),
                );
            }
            phys_ranges("Loaded app.pkg", [&app_range]);
        }
        packages
    }
}
