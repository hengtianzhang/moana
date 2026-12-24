//! Gather all Rust source files from the repository for use with `fmt --all-files`.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::{fs, io};

use crate::workspace::Workspace;

/// All `.rs` files within the repository, sorted by path relative to the workspace root directory.
///
/// Skip the active Cargo target directory and any older ones left by configuration changes. They
/// may contain generated sources. Also skip directories starting with `.`, including `.git` and any
/// worktree copies inside it.
pub(crate) fn rust_files(ws: &Workspace) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    collect(&ws.root, ws, &mut files)?;
    files.sort_unstable();
    Ok(files)
}

/// Recursively collect `.rs` files under `dir`.
fn collect(dir: &Path, ws: &Workspace, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        if kind.is_dir() {
            if !hidden(&entry.file_name()) && !cargo_target(&path, ws) {
                collect(&path, ws, files)?;
            }
        } else if kind.is_file() && path.extension() == Some(OsStr::new("rs")) {
            let relative = path.strip_prefix(&ws.root).unwrap_or(&path);
            files.push(relative.to_path_buf());
        }
    }
    Ok(())
}

/// Detect the active Cargo target directory and any directory with a Cargo-generated
/// `CACHEDIR.TAG` at its root.
fn cargo_target(dir: &Path, ws: &Workspace) -> bool {
    dir == ws.target_dir || dir.join("CACHEDIR.TAG").is_file()
}

/// Do not descend into hidden directories.
fn hidden(name: &OsStr) -> bool {
    name.as_encoded_bytes().starts_with(b".")
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::hidden;

    #[test]
    fn skips_only_hidden_dirs() {
        for name in [".git", ".claude"] {
            assert!(hidden(OsStr::new(name)), "{name}");
        }
        for name in ["crates", "target", "moana"] {
            assert!(!hidden(OsStr::new(name)), "{name}");
        }
    }
}
