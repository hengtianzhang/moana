//! 从磁盘或发布包读取生成工程所需的素材。

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Error};
use std::path::Path;

/// 工程配置与示例源码，以工作区内的文件名索引。
#[derive(Debug)]
pub struct Assets<'a> {
    files: BTreeMap<Cow<'a, str>, Cow<'a, str>>,
}

impl<'a> Assets<'a> {
    /// 使用独立生成器嵌入的素材。
    pub fn embedded(files: &[(&'a str, &'a str)]) -> Self {
        Self {
            files: files
                .iter()
                .map(|&(name, text)| (Cow::Borrowed(name), Cow::Borrowed(text)))
                .collect(),
        }
    }

    /// 读取素材目录及其引用的示例源码。
    ///
    /// # Errors
    /// 文件或目录无法读取，或文件内容不是 UTF-8 时返回错误。
    pub fn read(root: &Path) -> io::Result<Self> {
        let mut assets = Self { files: BTreeMap::new() };
        for name in [
            ".editorconfig",
            ".gitattributes",
            "clippy.toml",
            "rust-toolchain.toml",
            "rustfmt.toml",
            "workspace.toml",
        ] {
            let path = root.join(name.trim_start_matches('.'));
            assets.files.insert(Cow::Owned(name.to_owned()), Cow::Owned(fs::read_to_string(path)?));
        }
        assets.collect(root, &root.join("examples"))?;
        Ok(assets)
    }

    /// 按文件名字典序遍历素材。
    pub fn files(&self) -> impl Iterator<Item = (&str, &str)> {
        self.files.iter().map(|(name, text)| (name.as_ref(), text.as_ref()))
    }

    pub(crate) fn get(&self, name: &str) -> io::Result<&str> {
        self.files
            .get(name)
            .map(Cow::as_ref)
            .ok_or_else(|| Error::other(format!("missing asset {name}")))
    }

    fn collect(&mut self, root: &Path, dir: &Path) -> io::Result<()> {
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            if path.is_dir() {
                self.collect(root, &path)?;
            } else if matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("rs" | "toml" | "txt")
            ) {
                let name = path.strip_prefix(root).map_err(Error::other)?;
                // Cargo 打包会跳过子 crate，示例清单在素材目录内使用不同的文件名。
                let name = if name.file_name().is_some_and(|file| file == "manifest.toml") {
                    name.with_file_name("Cargo.toml")
                } else {
                    name.to_owned()
                };
                let name = name.to_string_lossy().replace('\\', "/");
                self.files.insert(Cow::Owned(name), Cow::Owned(fs::read_to_string(path)?));
            }
        }
        Ok(())
    }
}
