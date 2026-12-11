//! 将工作区中的示例、配置和 xtask 源码嵌入生成器。

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::{env, fs};

fn main() -> io::Result<()> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let linked = manifest.join("assets");
    let root = manifest.join("../..").canonicalize()?;
    let out =
        PathBuf::from(env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("missing OUT_DIR"))?);
    let mut assets = BTreeMap::new();
    for file in ["clippy.toml", "rust-toolchain.toml", "rustfmt.toml"] {
        assets.insert(file.to_owned(), linked.join(file));
    }
    // 以普通名称链接配置文件，避免 Git 读取符号链接形式的属性文件。
    for file in [".editorconfig", ".gitattributes"] {
        assets.insert(file.to_owned(), linked.join(file.trim_start_matches('.')));
    }
    collect(&linked, &linked.join("examples"), &mut assets)?;

    for file in ["Cargo.toml", "Cargo.lock", ".cargo/config.toml"] {
        assets.insert(file.to_owned(), root.join(file));
    }
    collect(&root, &root.join("tools/xtask"), &mut assets)?;

    let mut bundle = fs::File::create(out.join("assets.rs"))?;
    writeln!(bundle, "pub(crate) const FILES: &[(&str, &str)] = &[")?;
    for (name, path) in assets {
        println!("cargo::rerun-if-changed={}", path.display());
        let path = path.to_str().ok_or_else(|| io::Error::other("workspace path must be UTF-8"))?;
        writeln!(bundle, "({name:?}, include_str!({path:?})),")?;
    }
    writeln!(bundle, "];")?;

    let examples = linked.join("examples/qexample");
    let manifest: toml::Table =
        fs::read_to_string(examples.join("manifest.toml"))?.parse().map_err(io::Error::other)?;
    let bins =
        manifest["bin"].as_array().ok_or_else(|| io::Error::other("missing example binaries"))?;
    writeln!(bundle, "pub(crate) const EXAMPLES: &[(&str, &str)] = &[")?;
    for bin in bins {
        let name = bin["name"].as_str().ok_or_else(|| io::Error::other("missing example name"))?;
        let file = bin["path"].as_str().ok_or_else(|| io::Error::other("missing example path"))?;
        let source = fs::read_to_string(examples.join(file))?;
        let description = source
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("//! "))
            .ok_or_else(|| io::Error::other(format!("{file} needs a module description")))?;
        writeln!(bundle, "({name:?}, {description:?}),")?;
    }
    writeln!(bundle, "];")
}

fn collect(root: &Path, dir: &Path, assets: &mut BTreeMap<String, PathBuf>) -> io::Result<()> {
    println!("cargo::rerun-if-changed={}", dir.display());
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect(root, &path, assets)?;
        } else if matches!(
            path.extension().and_then(|ext| ext.to_str()),
            Some("rs" | "toml" | "txt")
        ) {
            let name = path.strip_prefix(root).map_err(io::Error::other)?;
            // Cargo 打包时会跳过子 crate，因此链接的示例清单使用不同的文件名。
            let name = if name.file_name().is_some_and(|file| file == "manifest.toml") {
                name.with_file_name("Cargo.toml")
            } else {
                name.to_owned()
            };
            assets.insert(name.to_string_lossy().replace('\\', "/"), path);
        }
    }
    Ok(())
}
