//! Static ELF linking for the Moana kernel.
//!
//! The kernel's `build.rs` calls [`genlinker`]. The loader enters `_head` in `.head.text.entry`
//! with the virtual address of `BootInfo` in `x0`. All kernels link at
//! [`moa_boot::KERNEL_LINK_BASE`]. Each core's private RAM layout determines the physical load
//! address. The image header stores the offset of the resident `__resume` entry from
//! `__kernel_start`.
//!
//! The page-aligned image spans `__kernel_start..__kernel_end`. After boot, the kernel can reclaim
//! the pages in `__init_start..__init_end`. The resident code, read-only data, writable data and
//! BSS each export a start symbol and an exclusive end symbol. The stack spans
//! `__stack_bottom..__stack_top`, with `SP` initially set to `__stack_top`.

use std::io::{self, Error};
use std::path::PathBuf;
use std::{env, fs};

use moa_boot::{KERNEL_LINK_BASE, KERNEL_RESUME_FIELD, KERNEL_STACK_SIZE};
use moa_sizes::Sizes;

/// Generate the kernel linker script and pass its path to Cargo.
///
/// Script generates only for `aarch64-unknown-none-softfloat`. The initialized section is at the
/// start of the image, separated from the resident section by 4 KiB, enabling page-level reclaim.
/// The loader establishes entry mappings based on the image span.
///
/// # Errors
///
/// Returns an error if `OUT_DIR` is missing or the write script fails.
pub fn genlinker() -> io::Result<()> {
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let abi = env::var("CARGO_CFG_TARGET_ABI").unwrap_or_default();
    if arch != "aarch64" || os != "none" || abi != "softfloat" {
        return Ok(());
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").ok_or_else(|| Error::other("missing OUT_DIR"))?);
    let path = out.join("moana-kernel.lds");
    let page_size = u64::SZ_4K;
    let script = include_str!("kernel.lds")
        .replace("@KERNEL_LINK_BASE@", &format!("{KERNEL_LINK_BASE:#x}"))
        .replace("@KERNEL_RESUME_FIELD@", &format!("{KERNEL_RESUME_FIELD:#x}"))
        .replace("@KERNEL_STACK_SIZE@", &format!("{KERNEL_STACK_SIZE:#x}"))
        .replace("@PAGE_SIZE@", &format!("{page_size:#x}"));
    fs::write(&path, script)?;
    println!("cargo::rustc-link-arg=-zmax-page-size={page_size}");
    println!("cargo::rustc-link-arg=-T{}", path.display());
    Ok(())
}
