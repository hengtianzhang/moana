//! Locate the boot package using linker symbols and validate its layout.

use core::ptr;

use moa_align::align_up;
use moa_boot::PAGE_SIZE;
use moa_uapi::{PhysAddr, PhysRange};

use super::load::PreparedPackages;
use crate::config::LoaderConfig;
use crate::drivers;
use crate::mmap::phys_ranges;

/// Borrowing the two boot packages inside the loader image.
#[derive(Debug)]
pub(crate) struct BootPackages {
    /// CPIO archive containing the kernel and the first user task image.
    pub(crate) kernel: &'static [u8],
    /// Number of application package bytes explained by the first user task.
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
                    // SAFETY: Two link-time symbols follow sequentially after the entry section,
                    // with all bytes of the package residing within the image.
                    unsafe { slice::from_raw_parts(start, end.addr() - start.addr()) }
                }

                // SAFETY: The linker script ensures the byte range of the packages, and both
                // packages are loaded prior to entering Rust.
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

    /// Place application packages and prepare per-core loading layouts.
    /// # Safety
    ///
    /// Static configuration must accurately describe the physical memory that is writable during
    /// this boot and its identity mapping. The source package must reside within the `loader`
    /// region, and during invocation, the application package's target region must be exclusively
    /// accessed. The loader exclusively owns the primary core's boot information until all
    /// secondary handoffs complete. When ITS is enabled, each core must have completed local GIC
    /// initialization, and devices have not yet issued MSI.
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
            // SAFETY: The primary core exclusively owns the boot resource region. The remaining
            // range excludes the application package pages.
            let used = unsafe { drivers::init_its::<C>(&remaining) };
            remaining.start = used.end;
            phys_ranges("ITS tables", [&used]);
        }
        // SAFETY: Before any kernel handoff the primary core exclusively owns each core's
        // configured private RAM.
        let packages = unsafe {
            PreparedPackages::new::<C>(primary, self.kernel, &app_range, loader, tables, &remaining)
        };
        if !self.app.is_empty() {
            // SAFETY: Paging pages are exclusively held by the loader and
            // have been identity-mapped.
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
