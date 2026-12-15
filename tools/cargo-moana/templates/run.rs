//! 构建并在 QEMU 中运行导出的示例。

mod cargo;
mod catalog;
mod example;
mod package;

use std::path::Path;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
pub use example::ExampleArgs;

#[derive(Subcommand)]
enum Task {
    /// Run a QEMU example or list the available examples.
    Run(ExampleArgs),
}

#[derive(Parser)]
#[command(bin_name = "cargo xtask", arg_required_else_help = true)]
struct Cli {
    /// Show full build output and the QEMU command.
    #[arg(short, long, global = true)]
    verbose: bool,

    #[command(subcommand)]
    task: Task,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let Task::Run(args) = cli.task;
    if example::execute(&args, cli.verbose, catalog::EXAMPLES, || {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").canonicalize()?;
        Ok(example::Workspace { user_assets: root.join("user/assets"), root })
    }) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
