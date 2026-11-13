//! 收集仓库中的全部 Rust 源文件，供 `fmt --all-files` 使用。

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::{fs, io};

use crate::workspace::Workspace;

/// 仓库内全部 `.rs` 文件，相对 workspace 根目录，按路径排序。
///
/// 跳过 Cargo 的 target 目录，以及所有以 `.` 开头的目录；
/// 前者除当前使用的以外，还包括切换 target 目录配置后遗留的旧目录，
/// 其中有构建脚本生成的源码；后者包括 `.git` 和其中可能存在的工作树副本。
pub(crate) fn rust_files(ws: &Workspace) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    collect(&ws.root, ws, &mut files)?;
    files.sort_unstable();
    Ok(files)
}

/// 递归收集 `dir` 下的 `.rs` 文件。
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

/// 是否为 Cargo 的 target 目录：当前使用的那个，或根目录带有 Cargo 所写 `CACHEDIR.TAG` 的。
fn cargo_target(dir: &Path, ws: &Workspace) -> bool {
    dir == ws.target_dir || dir.join("CACHEDIR.TAG").is_file()
}

/// 隐藏目录不进入。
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
