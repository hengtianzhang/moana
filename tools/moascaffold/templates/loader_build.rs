//! Embed the boot package and generate the loader linker script.

use std::path::{Path, PathBuf};
use std::{env, fs, io};

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    package(&out, "MOANA_KERNEL_PACKAGE", "kernel.pkg").unwrap();
    package(&out, "MOANA_APP_PACKAGE", "app.pkg").unwrap();
    moalinker_ldr::genlinker(LOAD_ADDRESS).unwrap();
    println!("cargo::rerun-if-changed=build.rs");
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
