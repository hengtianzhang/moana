//! Expand each subcommand into an ordered list of build steps.
//!
//! Each [`CargoTask`] selects its platforms and arguments. The `verify` command runs the same steps
//! as the individual subcommands, in order. All builds use Release.

use std::iter;
use std::process::Command;

use moaterm::Step;

use crate::cli::{Cmd, FmtArgs};
use crate::error::Result;
use crate::workspace::Workspace;
use crate::{cargo, config, sources};

/// Profile flag shared by every compilation step.
const RELEASE: &str = "--release";

/// Build platform: host, or a cross-target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Platform {
    Host,
    Cross(&'static str),
}

impl Platform {
    /// Target name shown in the progress display.
    const fn name(self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::Cross(target) => target,
        }
    }
}

/// A Cargo command and its platform-specific arguments.
struct CargoTask {
    /// Cargo subcommand, also serving as the group name for a step.
    sub: &'static str,
    /// Arguments for every platform.
    common: &'static [&'static str],
    /// Additional host arguments.
    host: &'static [&'static str],
    /// Include bare-metal targets. Tests run on the host only.
    cross: bool,
}

impl CargoTask {
    /// One step per applicable platform: host first, then each cross-target.
    fn steps(&self, ws: &Workspace) -> impl Iterator<Item = Step> {
        self.platforms().map(|platform| {
            let mut command = cargo::command();
            command.args(self.args(platform, &ws.host_only));
            step(ws, self.sub, platform.name(), command)
        })
    }

    /// Platform applicable to this task.
    fn platforms(&self) -> impl Iterator<Item = Platform> {
        let cross = config::CROSS_TARGETS.iter().copied().map(Platform::Cross);
        iter::once(Platform::Host).chain(cross.filter(|_| self.cross))
    }

    /// Cargo argument for a platform. Cross-target exclusion applies only to
    /// crates compiled on the host.
    fn args<'a>(&self, platform: Platform, host_only: &'a [String]) -> Vec<&'a str> {
        let mut args = vec![self.sub, "--workspace", RELEASE];
        args.extend_from_slice(self.common);
        match platform {
            Platform::Host => args.extend_from_slice(self.host),
            Platform::Cross(target) => {
                args.extend(["--target", target]);
                args.extend(host_only.iter().flat_map(|name| ["--exclude", name.as_str()]));
            },
        }
        args
    }
}

/// Build all host targets, including tests. Bare-metal targets lack libtest, so build only
/// libraries and binaries there.
const BUILD: CargoTask =
    CargoTask { sub: "build", common: &[], host: &["--all-targets"], cross: true };

/// Scope is the same as [`BUILD`].
const CLIPPY: CargoTask =
    CargoTask { sub: "clippy", common: &[], host: &["--all-targets"], cross: true };

/// Omit `--all-targets` so Cargo runs doctests.
const TEST: CargoTask = CargoTask { sub: "test", common: &[], host: &[], cross: false };

/// Document workspace crates and check their private items. Skip external dependencies.
const DOC: CargoTask = CargoTask {
    sub: "doc",
    common: &["--no-deps", "--document-private-items"],
    host: &[],
    cross: true,
};

/// Checks that `verify` runs after formatting, in order.
const CHECKS: [&CargoTask; 4] = [&BUILD, &CLIPPY, &TEST, &DOC];

/// All steps corresponding to the subcommand, ordered by execution sequence.
///
/// # Errors
///
/// Returns an I/O error when source file collection fails.
pub(crate) fn steps(cmd: &Cmd, ws: &Workspace) -> Result<Vec<Step>> {
    let (fmt_args, cargo) = tasks(cmd);
    let mut steps = Vec::new();
    if let Some(args) = fmt_args {
        steps.push(fmt(ws, args)?);
    }
    steps.extend(cargo.iter().flat_map(|task| task.steps(ws)));
    Ok(steps)
}

/// Command composition: optional formatting, followed by sequentially executed compilation tasks.
///
/// `verify` is composed of tasks from other subcommands in sequence.
const fn tasks(cmd: &Cmd) -> (Option<FmtArgs>, &'static [&'static CargoTask]) {
    match cmd {
        Cmd::Fmt(args) => (Some(*args), &[]),
        Cmd::Build => (None, &[&BUILD]),
        Cmd::Clippy => (None, &[&CLIPPY]),
        Cmd::Test => (None, &[&TEST]),
        Cmd::Doc => (None, &[&DOC]),
        Cmd::Verify(args) => (Some(*args), &CHECKS),
        Cmd::Example(_) | Cmd::Publish(_) => (None, &[]),
    }
}

/// Formatting: directly modifies the file. It does not compile, hence no
/// distinction between targets.
///
/// By default, `cargo fmt` discovers source code along the module tree.
/// When `--all-files` is used, it passes all `.rs` files in the repository to a single rustfmt
/// command, overriding module-level declarations inside macros beyond the module tree;
/// `skip_children` prevents the same file from being processed repeatedly through child modules.
fn fmt(ws: &Workspace, args: FmtArgs) -> Result<Step> {
    if !args.all_files {
        let mut command = cargo::command();
        command.args(["fmt", "--all"]);
        return Ok(step(ws, "fmt", "workspace", command));
    }
    let mut command = Command::new("rustfmt");
    command.args(["--config", "skip_children=true"]).args(sources::rust_files(ws)?);
    Ok(step(ws, "fmt", "all files", command))
}

/// Steps executed in the workspace root directory are displayed by group + target.
fn step(ws: &Workspace, group: &str, target: &str, mut command: Command) -> Step {
    command.current_dir(&ws.root);
    Step::new(group, target, command)
}

#[cfg(test)]
mod tests {
    use super::{BUILD, DOC, Platform, TEST, tasks};
    use crate::cli::{Cmd, FmtArgs};

    /// Human-readable name for the task, for easier assertion of order.
    fn names(cmd: &Cmd) -> Vec<String> {
        let (fmt, cargo) = tasks(cmd);
        let fmt = fmt.map(|args| format!("fmt all_files={}", args.all_files));
        fmt.into_iter().chain(cargo.iter().map(|task| task.sub.to_owned())).collect()
    }

    #[test]
    fn verify_composes_every_task_in_order() {
        let all_files = FmtArgs { all_files: true };
        assert_eq!(names(&Cmd::Verify(all_files)), [
            "fmt all_files=true",
            "build",
            "clippy",
            "test",
            "doc"
        ]);
        assert_eq!(names(&Cmd::Verify(FmtArgs { all_files: false }))[0], "fmt all_files=false");
    }

    #[test]
    fn test_runs_only_on_host() {
        assert_eq!(TEST.platforms().collect::<Vec<_>>(), [Platform::Host]);
        assert!(BUILD.platforms().count() > 1);
    }

    #[test]
    fn host_and_cross_args() {
        let host_only = ["moaterm".to_owned(), "xtask".to_owned()];
        assert_eq!(BUILD.args(Platform::Host, &host_only), [
            "build",
            "--workspace",
            "--release",
            "--all-targets"
        ]);
        assert_eq!(DOC.args(Platform::Cross("aarch64-unknown-none"), &host_only), [
            "doc",
            "--workspace",
            "--release",
            "--no-deps",
            "--document-private-items",
            "--target",
            "aarch64-unknown-none",
            "--exclude",
            "moaterm",
            "--exclude",
            "xtask",
        ]);
    }
}
