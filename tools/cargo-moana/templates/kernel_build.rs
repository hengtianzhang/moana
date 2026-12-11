//! 为内核选择板型配置并生成链接脚本。

use std::path::PathBuf;
use std::{env, fs, io};

fn main() -> io::Result<()> {
    println!("cargo::rerun-if-env-changed=MOANA_KERNEL_CONFIG");
    let config =
        env::var_os("MOANA_KERNEL_CONFIG").map_or_else(|| "board.rs".into(), PathBuf::from);
    println!("cargo::rerun-if-changed={}", config.display());
    let out =
        PathBuf::from(env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("missing OUT_DIR"))?);
    fs::copy(config, out.join("board.rs"))?;
    moalinker::genlinker()
}
