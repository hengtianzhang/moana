//! Moana 工程生成及仓库内示例运行入口。

mod assets;
mod board;
#[path = "../templates/cargo.rs"]
mod cargo;
mod catalog;
#[path = "../templates/example.rs"]
mod example;
mod generate;
#[path = "../templates/package.rs"]
mod package;

mod moa {
    pub(super) use moa_align as align;
    pub(super) use moa_sizes as sizes;
}

use std::io;
use std::path::Path;

pub use assets::Assets;
pub use example::ExampleArgs;
pub use generate::{Kind, create};

/// 列出仓库示例，或使用本地 Moana 依赖构建并运行所选示例。
///
/// 失败时输出诊断并返回 `false`。
#[must_use]
pub fn run_repository_example(repo: &Path, args: &ExampleArgs, verbose: bool) -> bool {
    let run = || -> io::Result<bool> {
        let repo = repo.canonicalize()?;
        let assets = Assets::read(&repo.join("tools/cargo-moana/assets"))?;
        let catalog = catalog::read(&assets)?;
        Ok(example::execute(args, verbose, &catalog, || {
            let target_dir = cargo::target_directory(&repo)?;
            let root =
                generate::refresh_examples(&repo, &target_dir, args.target, &assets, &catalog)?;
            Ok(example::Workspace { root, user_assets: repo.join("examples/qexample/assets") })
        }))
    };
    match run() {
        Ok(success) => success,
        Err(error) => {
            eprintln!("error: {error}");
            false
        },
    }
}
