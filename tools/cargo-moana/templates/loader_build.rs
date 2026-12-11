//! 选择加载器板型、嵌入启动包并生成链接脚本。

use std::path::{Path, PathBuf};
use std::{env, fs, io};

use moaqemu::Qemu;

fn main() -> io::Result<()> {
    println!("cargo::rerun-if-env-changed=MOANA_LOADER_CONFIG");
    let config =
        env::var_os("MOANA_LOADER_CONFIG").map_or_else(|| "board.rs".into(), PathBuf::from);
    println!("cargo::rerun-if-changed={}", config.display());
    let out =
        PathBuf::from(env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("missing OUT_DIR"))?);
    fs::copy(config, out.join("board.rs"))?;
    package(&out, "MOANA_KERNEL_PACKAGE", "kernel.pkg")?;
    package(&out, "MOANA_APP_PACKAGE", "app.pkg")?;
    moalinker_ldr::genlinker(Qemu::KERNEL_LOAD_ADDRESS)
}

fn package(out: &Path, key: &str, name: &str) -> io::Result<()> {
    println!("cargo::rerun-if-env-changed={key}");
    let path = if let Some(path) = env::var_os(key) {
        let path = fs::canonicalize(path)?;
        println!("cargo::rerun-if-changed={}", path.display());
        path
    } else {
        let path = out.join(name);
        fs::write(&path, [])?;
        path
    };
    println!("cargo::rustc-env={key}={}", path.display());
    Ok(())
}
