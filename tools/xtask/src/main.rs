//! Moana build task.
//!
//! Invoke as `cargo xtask <subcommand>` via the alias in `.cargo/config.toml`.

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
        // The reason for step failure has been provided by the step output
        // and is no longer repeated.
        Err(XtaskError::StepFailed) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        },
    }
}

/// Load workspace information, expand subcommands into steps, and execute them in order.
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
