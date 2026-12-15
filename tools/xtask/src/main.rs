//! moana 构建任务。
//!
//! 通过 `.cargo/config.toml` 中的别名以 `cargo xtask <子命令>` 调用。

mod cargo;
mod cli;
mod config;
mod error;
mod plan;
mod publish;
mod sources;
mod workspace;

use std::path::Path;
use std::process::ExitCode;

use clap::Parser;
use moascaffold::run_repository_example;
use moaterm::Runner;

use crate::cli::{Cli, Cmd};
use crate::error::{Result, XtaskError};
use crate::workspace::Workspace;

fn main() -> ExitCode {
    match run(&Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        // 步骤失败的原因已由步骤输出，不再重复。
        Err(XtaskError::StepFailed) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        },
    }
}

/// 加载 workspace 信息，把子命令展开为步骤并按顺序执行。
fn run(cli: &Cli) -> Result<()> {
    if let Cmd::Example(args) = &cli.cmd {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        return if run_repository_example(&repo, args, cli.verbose) {
            Ok(())
        } else {
            Err(XtaskError::StepFailed)
        };
    }
    let ws = Workspace::load()?;
    let (steps, mode) = match cli.cmd {
        Cmd::Publish(args) => {
            (publish::steps(&ws, args)?, if args.dry_run { " dry run" } else { "" })
        },
        _ => (plan::steps(&cli.cmd, &ws)?, ""),
    };
    let title = format!("moana {}{mode}", cli.cmd);
    let report = Runner::new(title, ws.log_dir(), cli.verbose).run(steps)?;
    if report.success() { Ok(()) } else { Err(XtaskError::StepFailed) }
}
