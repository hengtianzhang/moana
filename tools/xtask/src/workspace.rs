//! Workspace paths and host-only crates from `cargo metadata`.

use std::path::PathBuf;
use std::process::Stdio;

use serde::Deserialize;

use crate::error::{Result, XtaskError};
use crate::{cargo, config};

/// Metadata for matching local published dependencies in Cargo.
#[derive(Deserialize)]
pub(crate) struct Dependency {
    pub(crate) name: String,
    pub(crate) path: Option<PathBuf>,
    pub(crate) kind: Option<String>,
    pub(crate) registry: Option<String>,
    pub(crate) req: String,
}

/// A workspace member crate.
#[derive(Deserialize)]
pub(crate) struct Package {
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) manifest_path: PathBuf,
    pub(crate) publish: Option<Vec<String>>,
    pub(crate) dependencies: Vec<Dependency>,
}

/// Fields used in `cargo metadata` output.
#[derive(Deserialize)]
struct Metadata {
    workspace_root: PathBuf,
    target_directory: PathBuf,
    packages: Vec<Package>,
}

/// Workspace information required for a single run.
pub(crate) struct Workspace {
    /// Absolute path of the workspace root directory.
    pub(crate) root: PathBuf,
    /// The actual target directory used by Cargo takes into account configurations such as
    /// `CARGO_TARGET_DIR`.
    pub(crate) target_dir: PathBuf,
    /// Host-only crate names in lexicographic order. Exclude these crates from cross-compilation.
    pub(crate) host_only: Vec<String>,
    /// Workspace members returned by Cargo.
    pub(crate) packages: Vec<Package>,
}

impl Workspace {
    /// Run `cargo metadata --no-deps` and extract the required information.
    ///
    /// The Cargo error output is directly written to the terminal, and on failure,
    /// it returns its exit status.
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

    /// Step log directory: `<target>/xtask/`.
    pub(crate) fn log_dir(&self) -> PathBuf {
        self.target_dir.join("xtask")
    }
}
