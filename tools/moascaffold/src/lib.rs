//! Generate Moana projects and run examples from the repository.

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

/// List repository examples, or build and run a selected example using local Moana dependencies.
///
/// Output a diagnosis on failure and return `false`.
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
