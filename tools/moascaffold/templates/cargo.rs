//! Invoke the current toolchain's Cargo from the generated project.

use std::borrow::Borrow;
use std::env;
use std::ffi::OsStr;
use std::io::{self, Error};
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) fn command() -> Command {
    let program = env::var_os("CARGO").unwrap_or_else(|| env!("CARGO").into());
    Command::new(program)
}

pub(crate) fn target(command: &mut Command, target: &str, flags: &[impl Borrow<str>]) {
    if Path::new(target).extension() == Some(OsStr::new("json")) {
        command.arg("-Zjson-target-spec");
    }
    command
        .args(["--target", target, "-Zbuild-std=core"])
        .env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f"));
}

pub(crate) fn kernel(command: &mut Command, rust_target: &str, flags: &[impl Borrow<str>]) {
    target(command, rust_target, flags);
    command.args([
        "-Zpanic-immediate-abort",
        "--config",
        r#"profile.release.panic="immediate-abort""#,
    ]);
}

pub(crate) fn target_name(target: &str) -> &str {
    Path::new(target).file_stem().and_then(|name| name.to_str()).unwrap_or(target)
}

pub(crate) fn target_directory(root: &Path) -> io::Result<PathBuf> {
    let output = command()
        .current_dir(root)
        .args(["metadata", "--format-version=1", "--no-deps"])
        .output()?;
    if !output.status.success() {
        return Err(Error::other(String::from_utf8_lossy(&output.stderr).into_owned()));
    }
    let meta: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    meta["target_directory"]
        .as_str()
        .map(PathBuf::from)
        .ok_or_else(|| Error::other("cargo metadata omitted the target directory"))
}
