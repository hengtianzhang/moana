//! 把子命令展开为按顺序执行的步骤，便于审查构建覆盖范围。
//!
//! 编译类任务统一由 [`CargoTask`] 表描述，展开为各平台的步骤只有一套规则；
//! `verify` 依次组合其他子命令的任务。编译类命令只使用 release profile。

use std::iter;
use std::process::Command;

use moaterm::Step;

use crate::cli::{Cmd, FmtArgs};
use crate::error::Result;
use crate::workspace::Workspace;
use crate::{cargo, config, sources};

/// 所有编译类命令统一使用的 profile 参数。
const RELEASE: &str = "--release";

/// 编译平台：宿主，或某个交叉目标。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Platform {
    Host,
    Cross(&'static str),
}

impl Platform {
    /// 步骤展示用的目标名。
    const fn name(self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::Cross(target) => target,
        }
    }
}

/// 一个 cargo 编译类任务。
struct CargoTask {
    /// cargo 子命令，同时作为步骤的分组名。
    sub: &'static str,
    /// 每一步都加的参数。
    common: &'static [&'static str],
    /// 只加在宿主那一步的参数。
    host: &'static [&'static str],
    /// 是否覆盖交叉目标；测试需要运行产物，只在宿主执行。
    cross: bool,
}

impl CargoTask {
    /// 每个适用平台一步：宿主在前，随后是各交叉目标。
    fn steps(&self, ws: &Workspace) -> impl Iterator<Item = Step> {
        self.platforms().map(|platform| {
            let mut command = cargo::command();
            command.args(self.args(platform, &ws.host_only));
            step(ws, self.sub, platform.name(), command)
        })
    }

    /// 本任务适用的平台。
    fn platforms(&self) -> impl Iterator<Item = Platform> {
        let cross = config::CROSS_TARGETS.iter().copied().map(Platform::Cross);
        iter::once(Platform::Host).chain(cross.filter(|_| self.cross))
    }

    /// 某个平台上的 cargo 参数；交叉目标排除只在宿主编译的 crate。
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

/// 宿主编译全部 target（含测试代码）；裸机目标没有 libtest，只编译 lib 与 bin。
const BUILD: CargoTask =
    CargoTask { sub: "build", common: &[], host: &["--all-targets"], cross: true };

/// 覆盖范围与 [`BUILD`] 相同。
const CLIPPY: CargoTask =
    CargoTask { sub: "clippy", common: &[], host: &["--all-targets"], cross: true };

/// 不加 `--all-targets`：它会跳过文档测试。
const TEST: CargoTask = CargoTask { sub: "test", common: &[], host: &[], cross: false };

/// 只生成本仓库 crate 的文档，私有项一并生成和检查。
const DOC: CargoTask = CargoTask {
    sub: "doc",
    common: &["--no-deps", "--document-private-items"],
    host: &[],
    cross: true,
};

/// `verify` 在格式化之后依次执行的编译类任务。
const CHECKS: [&CargoTask; 4] = [&BUILD, &CLIPPY, &TEST, &DOC];

/// 子命令对应的全部步骤，按执行顺序排列。
///
/// # Errors
///
/// 收集源文件失败时返回 I/O 错误。
pub(crate) fn steps(cmd: &Cmd, ws: &Workspace) -> Result<Vec<Step>> {
    let (fmt_args, cargo) = tasks(cmd);
    let mut steps = Vec::new();
    if let Some(args) = fmt_args {
        steps.push(fmt(ws, args)?);
    }
    steps.extend(cargo.iter().flat_map(|task| task.steps(ws)));
    Ok(steps)
}

/// 子命令的组成：可选的格式化，随后依次执行的编译类任务。
///
/// `verify` 由其他子命令的任务依次组成。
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

/// 格式化：直接改写文件；它不编译，因此不区分目标。
///
/// 默认由 `cargo fmt` 沿模块树发现源码。
/// `--all-files` 时把仓库中全部 `.rs` 文件交给一条 rustfmt 命令，
/// 覆盖宏体内声明的模块等模块树之外的源码；`skip_children` 避免同一文件经子模块被重复处理。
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

/// 在 workspace 根目录执行的步骤，按“分组 + 目标”展示。
fn step(ws: &Workspace, group: &str, target: &str, mut command: Command) -> Step {
    command.current_dir(&ws.root);
    Step::new(group, target, command)
}

#[cfg(test)]
mod tests {
    use super::{BUILD, DOC, Platform, TEST, tasks};
    use crate::cli::{Cmd, FmtArgs};

    /// 任务的可读名，便于断言顺序。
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
