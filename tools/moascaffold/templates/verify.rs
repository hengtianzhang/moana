//! 格式化、编译和检查生成的工程。

mod cargo;
mod package;
mod targets;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::{fs, io};

use clap::{Args, Parser, Subcommand};
use moaterm::{Runner, Step};

use crate::targets::{
    APP_PACKAGE_LIMIT, CPU_COUNT, KERNEL_RUSTFLAGS, KERNEL_TARGET, LOADER_RUSTFLAGS, LOADER_TARGET,
    USER_RUSTFLAGS, USER_TARGET,
};

#[derive(Args)]
struct Format {
    /// 格式化工程中的所有 Rust 源文件
    #[arg(short, long)]
    all_files: bool,
}

#[derive(Subcommand)]
enum Task {
    /// 格式化源码
    Fmt(Format),
    /// 构建工程和启动镜像
    Build,
    /// 检查源码
    Clippy,
    /// 运行宿主测试
    Test,
    /// 生成文档
    Doc,
    /// 运行完整检查
    Verify(Format),
}

#[derive(Parser)]
#[command(bin_name = "cargo xtask", about = "Moana 工程开发工具")]
struct Cli {
    /// 显示命令的完整输出
    #[arg(short, long, global = true)]
    verbose: bool,

    #[command(subcommand)]
    task: Task,
}

#[derive(Clone, Copy)]
enum CargoTask {
    Clippy,
    Test,
    Doc,
}

impl CargoTask {
    const fn name(self) -> &'static str {
        match self {
            Self::Clippy => "clippy",
            Self::Test => "test",
            Self::Doc => "doc",
        }
    }

    fn command(self, root: &Path) -> Command {
        let mut command = command(root, self.name());
        if matches!(self, Self::Doc) {
            command.args(["--no-deps", "--document-private-items"]);
        }
        command
    }

    fn append(self, root: &Path, steps: &mut Vec<Step>) -> &'static str {
        let name = self.name();
        let mut host = self.command(root);
        host.arg("--workspace");
        if matches!(self, Self::Clippy) {
            host.arg("--all-targets");
        }
        steps.push(Step::new(name, "host", host).with_scope("workspace"));
        match self {
            Self::Clippy => {
                let targets = [
                    (KERNEL_TARGET, KERNEL_RUSTFLAGS),
                    (LOADER_TARGET, LOADER_RUSTFLAGS),
                    (USER_TARGET, USER_RUSTFLAGS),
                ];
                for (index, &(target, flags)) in targets.iter().enumerate() {
                    if targets[..index].contains(&(target, flags)) {
                        continue;
                    }
                    let mut check = self.command(root);
                    cargo::target(&mut check, target, flags);
                    check.args(["--workspace", "--exclude", "xtask"]);
                    steps.push(Step::new(name, target, check).with_scope("workspace"));
                }
            },
            Self::Doc => {
                for (scope, target, flags, packages) in [
                    ("kernel", KERNEL_TARGET, KERNEL_RUSTFLAGS, &["-p", "kernel"][..]),
                    ("loader", LOADER_TARGET, LOADER_RUSTFLAGS, &["-p", "loader"][..]),
                    ("user", USER_TARGET, USER_RUSTFLAGS, &["-p", "root", "-p", "apps"][..]),
                ] {
                    let mut doc = self.command(root);
                    cargo::target(&mut doc, target, flags);
                    doc.args(packages);
                    steps.push(Step::new(name, target, doc).with_scope(scope));
                }
            },
            Self::Test => {},
        }
        name
    }
}

fn command(root: &Path, subcommand: &str) -> Command {
    let mut command = cargo::command();
    command.current_dir(root).args([subcommand, "--release"]);
    command
}

fn append_build(root: &Path, target_dir: &Path, steps: &mut Vec<Step>) {
    let mut host = command(root, "build");
    host.arg("--workspace");
    steps.push(Step::new("build", "host", host).with_scope("workspace"));

    for package in ["apps", "root"] {
        let mut user = command(root, "build");
        user.args(["-p", package]);
        cargo::target(&mut user, USER_TARGET, USER_RUSTFLAGS);
        steps.push(Step::new("build", USER_TARGET, user).with_scope(package));
    }

    let mut kernel = command(root, "build");
    kernel.args(["-p", "kernel"]);
    cargo::kernel(&mut kernel, KERNEL_TARGET, KERNEL_RUSTFLAGS);
    steps.push(Step::new("build", KERNEL_TARGET, kernel).with_scope("kernel"));

    let output = target_dir.join("moana");
    let kernel_pkg = output.join("kernel.pkg");
    let app_pkg = output.join("app.pkg");
    let mut loader = command(root, "build");
    loader
        .args(["-p", "loader"])
        .env("MOANA_KERNEL_PACKAGE", &kernel_pkg)
        .env("MOANA_APP_PACKAGE", &app_pkg);
    cargo::target(&mut loader, LOADER_TARGET, LOADER_RUSTFLAGS);

    let kernel = target_dir.join(cargo::target_name(KERNEL_TARGET)).join("release/kernel");
    let user = target_dir.join(cargo::target_name(USER_TARGET)).join("release");
    let packages = Step::action("build", "", move || {
        fs::create_dir_all(output)?;
        package::write_kernel(&kernel_pkg, &kernel, &user.join("root"), CPU_COUNT)?;
        package::write_app(
            &app_pkg,
            &[("elf/app1", &user.join("app1")), ("elf/app2", &user.join("app2"))],
            APP_PACKAGE_LIMIT,
        )
    });
    steps.push(packages.with_scope("packages"));
    steps.push(Step::new("build", LOADER_TARGET, loader).with_scope("loader"));
}

fn main() -> ExitCode {
    match execute(Cli::parse()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        },
    }
}

fn execute(cli: Cli) -> io::Result<bool> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").canonicalize()?;
    let target_dir = cargo::target_directory(&root)?;
    let mut steps = Vec::new();
    let name = match cli.task {
        Task::Fmt(format) => {
            steps.push(fmt(&root, &target_dir, format.all_files)?);
            "fmt"
        },
        Task::Verify(format) => {
            steps.push(fmt(&root, &target_dir, format.all_files)?);
            append_build(&root, &target_dir, &mut steps);
            for task in [CargoTask::Clippy, CargoTask::Test, CargoTask::Doc] {
                task.append(&root, &mut steps);
            }
            "verify"
        },
        Task::Build => {
            append_build(&root, &target_dir, &mut steps);
            "build"
        },
        Task::Clippy => CargoTask::Clippy.append(&root, &mut steps),
        Task::Test => CargoTask::Test.append(&root, &mut steps),
        Task::Doc => CargoTask::Doc.append(&root, &mut steps),
    };
    let report =
        Runner::new(format!("moana {name}"), target_dir.join("xtask"), cli.verbose).run(steps)?;
    Ok(report.success())
}

fn fmt(root: &Path, target_dir: &Path, all_files: bool) -> io::Result<Step> {
    let mut command = if all_files {
        let mut paths = Vec::new();
        collect(root, target_dir, &mut paths)?;
        paths.sort_unstable();
        let mut command = Command::new("rustfmt");
        command.args(["--config", "skip_children=true"]).args(paths);
        command
    } else {
        let mut command = cargo::command();
        command.args(["fmt", "--all"]);
        command
    };
    command.current_dir(root);
    Ok(Step::new("fmt", "", command).with_scope(if all_files { "all files" } else { "workspace" }))
}

fn collect(dir: &Path, target_dir: &Path, paths: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = entry.path();
        if kind.is_dir() {
            if path != target_dir
                && !entry.file_name().to_string_lossy().starts_with('.')
                && !path.join("CACHEDIR.TAG").is_file()
            {
                collect(&path, target_dir, paths)?;
            }
        } else if kind.is_file() && path.extension().is_some_and(|ext| ext == "rs") {
            paths.push(path);
        }
    }
    Ok(())
}
