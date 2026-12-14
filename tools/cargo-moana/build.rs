//! 将发布素材中的示例和配置嵌入生成器。

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::{env, fs};

fn main() -> io::Result<()> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let linked = manifest.join("assets");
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

    let mut bundle = fs::File::create(out.join("assets.rs"))?;
    writeln!(bundle, "pub(crate) const FILES: &[(&str, &str)] = &[")?;
    for (name, path) in assets {
        println!("cargo::rerun-if-changed={}", path.display());
        let path = path.to_str().ok_or_else(|| io::Error::other("workspace path must be UTF-8"))?;
        writeln!(bundle, "({name:?}, include_str!({path:?})),")?;
    }
    writeln!(bundle, "];")?;
    let lints = workspace_lints(&linked.join("workspace.toml"))?;
    writeln!(bundle, "pub(crate) const LINTS: &str = {:?};", lints.trim())?;

    write_examples(&linked.join("examples/qexample"), fs::File::create(out.join("examples.rs"))?)
}

fn write_examples(examples: &Path, mut output: impl Write) -> io::Result<()> {
    let manifest: toml::Table =
        fs::read_to_string(examples.join("manifest.toml"))?.parse().map_err(io::Error::other)?;
    let bins =
        manifest["bin"].as_array().ok_or_else(|| io::Error::other("missing example binaries"))?;
    let mut categories = [
        ("startup", "启动与运行时", Vec::new()),
        ("memory", "能力空间与虚拟内存", Vec::new()),
        ("threads", "线程与调度", Vec::new()),
        ("ipc", "IPC 与通知", Vec::new()),
        ("exceptions", "故障、调试与中断", Vec::new()),
        ("power", "电源管理", Vec::new()),
    ];
    for bin in bins {
        let name = bin["name"].as_str().ok_or_else(|| io::Error::other("missing example name"))?;
        let file = bin["path"].as_str().ok_or_else(|| io::Error::other("missing example path"))?;
        let category = if file == "src/main.rs" {
            Some("startup")
        } else {
            file.strip_prefix("src/bin/").and_then(|tail| tail.split_once('/')).map(|(key, _)| key)
        };
        let (_, _, items) = categories
            .iter_mut()
            .find(|(key, ..)| Some(*key) == category)
            .ok_or_else(|| io::Error::other(format!("unknown example category: {file}")))?;
        let source = fs::read_to_string(examples.join(file))?;
        let description = source
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("//! "))
            .ok_or_else(|| io::Error::other(format!("{file} needs a module description")))?;
        items.push((name, description.to_owned()));
    }
    writeln!(output, "pub(crate) const EXAMPLES: &[(&str, &[(&str, &str)])] = &[")?;
    for (_, title, items) in categories {
        if items.is_empty() {
            continue;
        }
        writeln!(output, "    ({title:?}, &[")?;
        for (name, description) in items {
            writeln!(output, "        ({name:?}, {description:?}),")?;
        }
        writeln!(output, "    ]),")?;
    }
    writeln!(output, "];")
}

fn workspace_lints(path: &Path) -> io::Result<String> {
    println!("cargo::rerun-if-changed={}", path.display());
    let manifest = fs::read_to_string(path)?;
    let mut lints = String::new();
    let mut in_lints = false;
    for line in manifest.split_inclusive('\n') {
        let header = line.trim_start();
        if header.starts_with('[') {
            in_lints = header.starts_with("[workspace.lints.");
        }
        if in_lints {
            lints.push_str(line);
        }
    }
    Ok(lints)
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
