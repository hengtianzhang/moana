//! Embed the example source code and configuration into a standalone generator.

use std::env;
use std::fs::File;
use std::io::{self, Error, Write};
use std::path::{Path, PathBuf};

use moascaffold::Assets;

fn main() -> io::Result<()> {
    println!("cargo::rerun-if-changed=assets");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let assets = Assets::read(&root)?;
    let out = PathBuf::from(env::var_os("OUT_DIR").ok_or_else(|| Error::other("missing OUT_DIR"))?);
    let mut bundle = File::create(out.join("assets.rs"))?;
    writeln!(bundle, "const FILES: &[(&str, &str)] = &[")?;
    for (name, text) in assets.files() {
        writeln!(bundle, "({name:?}, {text:?}),")?;
    }
    writeln!(bundle, "];")
}
