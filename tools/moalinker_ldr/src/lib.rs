//! 裸机加载器的静态 ELF 链接支持。
//!
//! 板级 `build.rs` 调用 [`genlinker`]，传入加载器的物理加载地址。
//! 镜像链接地址与物理加载地址相同，入口 `_head` 由加载器运行时宏生成。
//! 启动栈由 `moana_ldr` 管理。

use std::path::PathBuf;
use std::{env, fs, io};

use moa_align::is_aligned;
use moa_sizes::Sizes;

const INSTRUCTION_ALIGN: u64 = 4;

/// 生成加载器链接脚本并向 Cargo 传入脚本路径。
///
/// `load_address` 是 `_head` 的物理地址，须按 `AArch64` 指令对齐。
/// `.boot.packages` 保留内核包和应用包的文件字节，并为两个包分别导出起止符号。
/// BSS 前预留一张 PGD 和三张 PUD。填表前须清零 `boot_pgd` 到 `boot_pgtables_end`。
/// BSS 只占内存，启动代码应清零 `_sbss` 到 `_ebss` 的字节区间。
///
/// # Errors
/// 目标不受支持、地址无效、缺少 `OUT_DIR` 或写入失败时返回错误。
pub fn genlinker(load_address: u64) -> io::Result<()> {
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let abi = env::var("CARGO_CFG_TARGET_ABI").unwrap_or_default();
    if arch != "aarch64" || os != "none" || abi != "softfloat" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected aarch64-unknown-none-softfloat",
        ));
    }
    if !is_aligned(load_address, INSTRUCTION_ALIGN) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "load address must be 4-byte aligned",
        ));
    }
    let out =
        PathBuf::from(env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("missing OUT_DIR"))?);
    let path = out.join("moana-loader.lds");
    let page_size = u64::SZ_4K;
    let script = include_str!("loader.lds")
        .replace("@LOAD_ADDRESS@", &format!("{load_address:#x}"))
        .replace("@PAGE_SIZE@", &format!("{page_size:#x}"));
    fs::write(&path, script)?;
    println!("cargo::rustc-link-arg=-zmax-page-size={page_size}");
    println!("cargo::rustc-link-arg=-T{}", path.display());
    Ok(())
}
