//! Format, compile, and verify the generated project.

mod cargo;
mod package;
mod targets;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::{fs, io};

use clap::{Args, Parser, Subcommand};
use moaterm::{Runner, Step};

use crate::targets::{
    APP_PACKAGE_LIMIT, CPU_GROUPS, KERNELS, LOADER_RUSTFLAGS, LOADER_TARGET, USER_RUSTFLAGS,
    USER_TARGET,
};

#[derive(Args)]
struct Format {
    /// Format all Rust source files in the project
    #[arg(short, long)]
    all_files: bool,
}

#[derive(Subcommand)]
enum Task {
    /// Format the source files
    Fmt(Format),
    /// Build the project and boot image
    Build,
    /// Lint the source files
    Clippy,
    /// Run host tests
    Test,
    /// Generate documentation
    Doc,
    /// Run all checks
    Verify(Format),
}

#[derive(Parser)]
#[command(bin_name = "cargo xtask", about = "Development tools for Moana projects")]
struct Cli {
    /// Show full command output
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
        if matches!(self, Self::Test) {
            return name;
        }
        for kernel in KERNELS {
            let mut check = self.command(root);
            check.args(["-p", "kernel", "--bin", kernel.bin]);
            cargo::target(&mut check, kernel.target, kernel.flags);
            steps.push(Step::new(name, kernel.target, check).with_scope(kernel.bin));
        }
        for (scope, target, flags, packages) in [
            ("loader", LOADER_TARGET, LOADER_RUSTFLAGS, &["-p", "loader"][..]),
            ("user", USER_TARGET, USER_RUSTFLAGS, &["-p", "root", "-p", "apps"][..]),
        ] {
            let mut check = self.command(root);
            check.args(packages);
            cargo::target(&mut check, target, flags);
            steps.push(Step::new(name, target, check).with_scope(scope));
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

    let mut kernels = Vec::with_capacity(KERNELS.len());
    for kernel in KERNELS {
        let mut build = command(root, "build");
        build.args(["-p", "kernel", "--bin", kernel.bin]);
        cargo::kernel(&mut build, kernel.target, kernel.flags);
        steps.push(Step::new("build", kernel.target, build).with_scope(kernel.bin));
        let path =
            target_dir.join(cargo::target_name(kernel.target)).join("release").join(kernel.bin);
        kernels.push((kernel.bin, path));
    }

    let output = target_dir.join("moana");
    let kernel_pkg = output.join("kernel.pkg");
    let app_pkg = output.join("app.pkg");
    let mut loader = command(root, "build");
    loader
        .args(["-p", "loader"])
        .env("MOANA_KERNEL_PACKAGE", &kernel_pkg)
        .env("MOANA_APP_PACKAGE", &app_pkg);
    cargo::target(&mut loader, LOADER_TARGET, LOADER_RUSTFLAGS);

    let user = target_dir.join(cargo::target_name(USER_TARGET)).join("release");
    let packages = Step::action("build", "", move || {
        fs::create_dir_all(output)?;
        let kernels =
            kernels.iter().map(|&(name, ref path)| (name, path.as_path())).collect::<Vec<_>>();
        package::write_kernel(
            &kernel_pkg,
            &kernels,
            &user.join("root"),
            CPU_GROUPS.iter().copied(),
        )?;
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
