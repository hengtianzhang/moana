//! 根据链接符号取得启动包，并校验供装载使用的布局。

use core::ptr;

use moa_align::align_up;
use moa_boot::PAGE_SIZE;
use moa_uapi::{PhysAddr, PhysRange};

use super::load::PreparedPackages;
use crate::config::LoaderConfig;
use crate::drivers;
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
                    // SAFETY: 两个链接符号按顺序位于入口段之后，包的全部字节在镜像内。
                    unsafe { slice::from_raw_parts(start, end.addr() - start.addr()) }
                }

                // SAFETY: 链接脚本保证包的字节范围，且进入 Rust 前已加载这两个包。
                unsafe {
                    Self {
                        kernel: package_bytes(
                            &raw const __kernel_pkg_start,
                            &raw const __kernel_pkg_end,
                        ),
                        app: package_bytes(&raw const __app_pkg_start, &raw const __app_pkg_end),
                    }
                }
            }
        },
        _ => {
            pub(crate) const fn from_linker() -> Self {
                Self { kernel: &[], app: &[] }
            }
        },
    }

    /// 放置应用包并准备各核的装载布局。
    /// # Safety
    /// 静态配置须如实描述本次启动可写的物理内存及其恒等映射。
    /// 源包须位于 `loader` 区间内，调用期间须独占应用包的目标区间。
    /// 主核的启动信息由加载器独占至所有从核交接完成。
    /// 启用 ITS 时，各核须已完成本地 GIC 初始化，设备尚未发送 MSI。
    pub(crate) unsafe fn prepare<'a, C: LoaderConfig>(
        &'a self,
        primary: usize,
        loader: &'a PhysRange,
        tables: &'a PhysRange,
    ) -> PreparedPackages<'a> {
        let region = &C::BOOT_RESOURCES.ram;
        let app_len = self.app.len() as u64;
        let mut remaining = *region;
        let app_range = if app_len == 0 {
            PhysRange::new(0, 0)
        } else {
            assert!(
                app_len <= region.end.value() - region.start.value(),
                "app.pkg exceeds BOOT_RESOURCES RAM"
            );
            let range = PhysRange::from(region.start, app_len);
            remaining.start = PhysAddr::from(align_up(range.end.value(), PAGE_SIZE));
            range
        };
        let app_pages_end = remaining.start;
        if !C::ITS.instances.is_empty() {
            // SAFETY: 启动资源区由主核独占，应用包页已从剩余区间划出。
            let used = unsafe { drivers::init_its::<C>(&remaining) };
            remaining.start = used.end;
            phys_ranges("ITS tables", [&used]);
        }
        // SAFETY: 主核在交接任何内核之前独占各核已配置的私有 RAM。
        let packages = unsafe {
            PreparedPackages::new::<C>(primary, self.kernel, &app_range, loader, tables, &remaining)
        };
        if !self.app.is_empty() {
            // SAFETY: 包页由加载器独占，且已恒等映射。
            unsafe {
                ptr::copy_nonoverlapping(
                    self.app.as_ptr(),
                    app_range.start.value() as *mut u8,
                    self.app.len(),
                );
                let end = app_range.end.value();
                let padding = app_pages_end.value() - end;
                ptr::write_bytes(end as *mut u8, 0, usize::try_from(padding).unwrap());
            }
            phys_ranges("Loaded app.pkg", [&app_range]);
        }
        packages
    }
}
