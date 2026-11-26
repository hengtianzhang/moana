//! Moana 内核的静态 ELF 链接支持。
//!
//! 内核二进制的 `build.rs` 调用 [`genlinker`]。内核在
//! `.head.text.entry` 中定义入口 `_head`，加载器通过 `x0` 传入
//! `BootInfo` 的内核虚拟地址。内核以 [`moa_boot::KERNEL_LINK_BASE`] 链接，
//! 加载器根据各核的私有 RAM 布局确定物理装载地址。
//!
//! `__kernel_start..__kernel_end` 是按页对齐的内核映像区间，
//! `__init_start..__init_end` 是可在启动结束后按页回收的子区间。
//! 常驻的代码、只读数据、可写数据和 BSS 各自导出起止符号，末端均为开区间。
//! `__stack_bottom..__stack_top` 是常驻内核栈的范围，入口用 `__stack_top` 设置 `SP`。

use std::path::PathBuf;
use std::{env, fs, io};

use moa_boot::{KERNEL_LINK_BASE, KERNEL_STACK_SIZE, KERNEL_WINDOW_BASE};
use moa_sizes::Sizes;

const KERNEL_WINDOW_END: u64 = KERNEL_WINDOW_BASE + u64::SZ_1G;

/// 生成内核链接脚本并向 Cargo 传入脚本路径。
///
/// 目标须为 `aarch64-unknown-none-softfloat`。初始化区位于映像起点，
/// 与常驻区按 4 KiB 分隔，以便按页回收。映像末端须位于 1 GiB 入口窗口内。
///
/// # Errors
/// 目标不受支持、缺少 `OUT_DIR` 或写入脚本失败时返回错误。
pub fn genlinker() -> io::Result<()> {
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let abi = env::var("CARGO_CFG_TARGET_ABI").unwrap_or_default();
    if arch != "aarch64" || os != "none" || abi != "softfloat" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected aarch64-unknown-none-softfloat",
        ));
    }
    let out =
        PathBuf::from(env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("missing OUT_DIR"))?);
    let path = out.join("moana-kernel.lds");
    let page_size = u64::SZ_4K;
    let script = include_str!("kernel.lds")
        .replace("@KERNEL_LINK_BASE@", &format!("{KERNEL_LINK_BASE:#x}"))
        .replace("@KERNEL_WINDOW_END@", &format!("{KERNEL_WINDOW_END:#x}"))
        .replace("@KERNEL_STACK_SIZE@", &format!("{KERNEL_STACK_SIZE:#x}"))
        .replace("@PAGE_SIZE@", &format!("{page_size:#x}"));
    fs::write(&path, script)?;
    println!("cargo::rustc-link-arg=-zmax-page-size={page_size}");
    println!("cargo::rustc-link-arg=-T{}", path.display());
    Ok(())
}
