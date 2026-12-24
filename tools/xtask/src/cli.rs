//! Command-line options for `cargo xtask`.
//!
//! Builds always use Release, so no command takes a profile argument.

use std::fmt;

use clap::{Args, Parser, Subcommand};
use moascaffold::ExampleArgs;

/// Format arguments shared between `fmt` and `verify`.
#[derive(Clone, Copy, Args)]
pub(crate) struct FmtArgs {
    /// Format every `.rs` file in the repository, including files outside the module tree such as
    /// modules declared in macro bodies.
    #[arg(
        long,
        short = 'a',
        help = "Format every .rs file in the repository, including files outside the module tree"
    )]
    pub(crate) all_files: bool,
}

/// Cargo publish options.
#[derive(Clone, Copy, Args)]
pub(crate) struct PublishArgs {
    /// Package and verify the workspace's publishable crates without uploading them.
    #[arg(short = 'n', long, help = "Package and verify crates without uploading")]
    pub(crate) dry_run: bool,
    /// Wait and retry when rate limiting on the server side.
    #[arg(short, long, help = "Wait and retry when crates.io rate limits uploads")]
    pub(crate) wait: bool,
}

/// All subcommands. Declaration order determines the display order in `--help`.
#[derive(Subcommand)]
pub(crate) enum Cmd {
    /// Format all workspace members, directly rewriting files.
    #[command(about = "Format all workspace members")]
    Fmt(FmtArgs),
    /// Build once for the host and once per cross-compilation target.
    #[command(about = "Build for the host and every cross target")]
    Build,
    /// Run Clippy once for the host and once per cross-compilation target.
    #[command(about = "Run clippy for the host and every cross target")]
    Clippy,
    /// Run tests on the host.
    #[command(about = "Run tests on the host")]
    Test,
    /// The host generates one document for each cross-target.
    #[command(about = "Build docs for the host and every cross target")]
    Doc,
    /// Run in sequence: fmt, build, clippy, test, doc. Formatting arguments are
    /// the same as those for `fmt`.
    #[command(about = "Run fmt, build, clippy, test and doc in order")]
    Verify(FmtArgs),
    /// Build and run the QEMU example.
    #[command(about = "Run a QEMU example or list the available examples")]
    Example(ExampleArgs),
    /// Publish a crate to crates.io in workspace dependency order.
    #[command(about = "Publish workspace crates to crates.io")]
    Publish(PublishArgs),
}

impl fmt::Display for Cmd {
    /// Output the subcommand name, matching the command-line syntax exactly.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Fmt(_) => "fmt",
            Self::Build => "build",
            Self::Clippy => "clippy",
            Self::Test => "test",
            Self::Doc => "doc",
            Self::Verify(_) => "verify",
            Self::Example(_) => "example",
            Self::Publish(_) => "publish",
        })
    }
}

/// Top-level commands.
#[derive(Parser)]
#[command(name = "xtask", bin_name = "cargo xtask", about = "moana build tasks")]
pub(crate) struct Cli {
    /// Show the full output of each command, rather than just a single line of progress.
    #[arg(long, short = 'v', global = true, help = "Show the full output of every command")]
    pub(crate) verbose: bool,
    /// The subcommand to execute.
    #[command(subcommand)]
    pub(crate) cmd: Cmd,
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::{Cli, Cmd};

    /// Parse the command line and return the `all_files` formatting flag, or `None` for subcommands
    /// without formatting options.
    fn all_files(args: &[&str]) -> Option<bool> {
        match Cli::try_parse_from(args).expect("valid arguments").cmd {
            Cmd::Fmt(args) | Cmd::Verify(args) => Some(args.all_files),
            _ => None,
        }
    }

    #[test]
    fn fmt_and_verify_accept_all_files() {
        for cmd in ["fmt", "verify"] {
            assert_eq!(all_files(&["xtask", cmd]), Some(false));
            assert_eq!(all_files(&["xtask", cmd, "--all-files"]), Some(true));
            assert_eq!(all_files(&["xtask", cmd, "-a"]), Some(true));
        }
        assert_eq!(all_files(&["xtask", "build"]), None);
    }
}
