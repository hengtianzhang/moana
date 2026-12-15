//! Moana 工程生成及仓库内示例运行入口。

mod board;
#[path = "../templates/cargo.rs"]
mod cargo;
#[path = "../templates/example.rs"]
mod example;
mod generate;
#[path = "../templates/package.rs"]
mod package;

mod moa {
    pub(super) use moa_align as align;
    pub(super) use moa_sizes as sizes;
}

use std::path::Path;

pub use example::ExampleArgs;
pub use generate::{Kind, create};

/// 列出仓库示例，或使用本地 Moana 依赖构建并运行所选示例。
///
/// 失败时输出诊断并返回 `false`。
#[must_use]
pub fn run_repository_example(repo: &Path, args: &ExampleArgs, verbose: bool) -> bool {
    example::execute(args, verbose, generate::EXAMPLES, || {
        let repo = repo.canonicalize()?;
        let target_dir = cargo::target_directory(&repo)?;
        let root = generate::refresh_examples(&repo, &target_dir)?;
        Ok(example::Workspace { root, user_assets: repo.join("examples/qexample/assets") })
    })
}
