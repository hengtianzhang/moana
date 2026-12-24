//! Read project generation assets from disk or from the published package.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Error};
use std::path::Path;

/// Project configuration and example sources indexed by workspace file name.
#[derive(Debug)]
pub struct Assets<'a> {
    files: BTreeMap<Cow<'a, str>, Cow<'a, str>>,
}

impl<'a> Assets<'a> {
    /// Use the assets embedded in the standalone generator.
    pub fn embedded(files: &[(&'a str, &'a str)]) -> Self {
        Self {
            files: files
                .iter()
                .map(|&(name, text)| (Cow::Borrowed(name), Cow::Borrowed(text)))
                .collect(),
        }
    }

    /// Read the asset directory and the example sources it references.
    ///
    /// # Errors
    ///
    /// Returns an error when the file or directory cannot be read, or the
    /// file content is not UTF-8.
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

    /// Visit assets in lexicographic order by file name.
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
                // Cargo skips nested crates when packaging, so the example manifests use different
                // file names in the asset directory.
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
