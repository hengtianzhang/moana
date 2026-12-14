//! workspace 信息：由 `cargo metadata` 得到根目录、target 目录与只在宿主编译的 crate。

use std::path::PathBuf;
use std::process::Stdio;

use serde::Deserialize;

use crate::error::{Result, XtaskError};
use crate::{cargo, config};

/// 一个 workspace 成员包。
#[derive(Deserialize)]
pub(crate) struct Package {
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) manifest_path: PathBuf,
    pub(crate) publish: Option<Vec<String>>,
    pub(crate) dependencies: Vec<Dependency>,
}

/// 用于匹配本地发布依赖的 Cargo 元数据。
#[derive(Deserialize)]
pub(crate) struct Dependency {
    pub(crate) name: String,
    pub(crate) path: Option<PathBuf>,
    pub(crate) kind: Option<String>,
    pub(crate) registry: Option<String>,
    pub(crate) req: String,
}

/// `cargo metadata` 输出中用到的字段。
#[derive(Deserialize)]
struct Metadata {
    workspace_root: PathBuf,
    target_directory: PathBuf,
    packages: Vec<Package>,
}

/// 一次运行所需的 workspace 信息。
pub(crate) struct Workspace {
    /// workspace 根目录的绝对路径。
    pub(crate) root: PathBuf,
    /// Cargo 实际使用的 target 目录，已考虑 `CARGO_TARGET_DIR` 等配置。
    pub(crate) target_dir: PathBuf,
    /// 只在宿主编译的 crate 名（字典序），交叉编译时排除。
    pub(crate) host_only: Vec<String>,
    /// Cargo 返回的工作区成员。
    pub(crate) packages: Vec<Package>,
}

impl Workspace {
    /// 运行 `cargo metadata --no-deps` 并整理出所需信息。
    ///
    /// Cargo 的错误输出直接写到终端，失败时返回其退出状态。
    pub(crate) fn load() -> Result<Self> {
        let args = ["metadata", "--format-version=1", "--no-deps"];
        let output = cargo::command().args(args).stderr(Stdio::inherit()).output()?;
        if !output.status.success() {
            return Err(XtaskError::CommandFailed {
                cmd: format!("cargo {}", args.join(" ")),
                status: output.status,
            });
        }
        let meta: Metadata = serde_json::from_slice(&output.stdout)?;

        let root = &meta.workspace_root;
        let mut host_only: Vec<String> = meta
            .packages
            .iter()
            .filter(|pkg| {
                pkg.manifest_path.strip_prefix(root).is_ok_and(|path| {
                    config::HOST_ONLY_DIRS.iter().any(|dir| path.starts_with(dir))
                })
            })
            .map(|pkg| pkg.name.clone())
            .collect();
        host_only.sort_unstable();

        Ok(Self {
            root: meta.workspace_root,
            target_dir: meta.target_directory,
            host_only,
            packages: meta.packages,
        })
    }

    /// 步骤日志目录：`<target>/xtask/`。
    pub(crate) fn log_dir(&self) -> PathBuf {
        self.target_dir.join("xtask")
    }
}
