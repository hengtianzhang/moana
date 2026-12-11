//! 构建并在 QEMU 中运行导出的示例。

mod board;
mod cargo;
mod catalog;
mod package;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::{fs, io};

use clap::{Parser, Subcommand};
use moatargets::{Scope, TargetId};

use crate::board::{Board, default_target};
use crate::catalog::{EXAMPLES, TARGET};

#[derive(Parser)]
#[command(bin_name = "cargo xtask", arg_required_else_help = true)]
struct Cli {
    /// List examples with their descriptions.
    #[arg(short, long, global = true)]
    list: bool,

    #[command(subcommand)]
    task: Option<Task>,
}

#[derive(Subcommand)]
enum Task {
    /// Build and boot one example in QEMU.
    Run {
        /// Example from the catalog.
        #[arg(short, long, default_value = "hello")]
        example: String,
    },
}

struct Build<'a> {
    root: &'a Path,
    artifacts: &'a Path,
}

impl Build<'_> {
    fn binary(&self, package: &str, binary: &str, target: &str, flags: &[String]) -> Command {
        let mut command = cargo::command();
        command
            .current_dir(self.root)
            .args(["build", "--release", "-p", package, "--bin", binary, "--target", target])
            .arg("--target-dir")
            .arg(self.artifacts)
            .env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f"));
        command
    }

    fn artifact(&self, target: &str, name: &str) -> PathBuf {
        self.artifacts.join(target).join("release").join(name)
    }
}

fn main() -> ExitCode {
    match execute(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        },
    }
}

fn execute(cli: Cli) -> io::Result<()> {
    if cli.list {
        for (name, description) in EXAMPLES {
            println!("{name:<22} {description}");
        }
        return Ok(());
    }
    let Some(Task::Run { example }) = cli.task else {
        return Err(io::Error::other("expected run or --list"));
    };
    let name = example.replace('-', "_");
    if !EXAMPLES.iter().any(|(name_in_catalog, _)| *name_in_catalog == name) {
        return Err(io::Error::other(format!("unknown example {example:?}; use --list")));
    }
    let target = match TARGET {
        Some(name) => {
            TargetId::find(name).ok_or_else(|| io::Error::other("unknown configured target"))?
        },
        None => default_target(&name),
    };
    run(target, &name)
}

fn run(target: TargetId, example: &str) -> io::Result<()> {
    let board = Board::new(target, Some(example))?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").canonicalize()?;
    let output = target_directory(&root)?.join("moana").join(target.name()).join(example);
    fs::create_dir_all(&output)?;
    let artifacts = output.join("build");
    let build = Build { root: &root, artifacts: &artifacts };
    let kernel_config = output.join("kernel.rs");
    package::write_if_changed(&kernel_config, board.kernel_source(Some(example)).as_bytes())?;
    let kernel_target = board.qemu.target.build.kernel.triple;
    let user_target = board.qemu.target.build.user.triple;

    checked(&mut build.binary("user", example, user_target, &board.core.rustflags(Scope::User)))?;
    checked(
        build
            .binary("kernel", "kernel", kernel_target, &board.core.rustflags(Scope::Kernel))
            .env("MOANA_KERNEL_CONFIG", &kernel_config),
    )?;

    let kernel_pkg = output.join("kernel.pkg");
    let app_pkg = output.join("app.pkg");
    package::write_kernel(
        &kernel_pkg,
        &build.artifact(kernel_target, "kernel"),
        &build.artifact(user_target, example),
        board.cpus.len(),
    )?;
    if example == "apppkg" {
        package::write_app(&app_pkg, &root.join("user/assets/apppkg/message.txt"))?;
    } else {
        package::write_if_changed(&app_pkg, &[])?;
    }
    let loader_config = output.join("loader.rs");
    let app_len = fs::metadata(&app_pkg)?.len();
    package::write_if_changed(
        &loader_config,
        board.loader_source(Some(example), app_len).as_bytes(),
    )?;
    let loader_target = board.loader.target_triple();
    checked(
        build
            .binary("loader", "loader", loader_target, board.loader.rustflags())
            .env("MOANA_LOADER_CONFIG", &loader_config)
            .env("MOANA_KERNEL_PACKAGE", &kernel_pkg)
            .env("MOANA_APP_PACKAGE", &app_pkg),
    )?;

    let image = output.join("loader.bin");
    checked(
        Command::new(llvm_objcopy()?)
            .args(["-O", "binary"])
            .arg(build.artifact(loader_target, "loader"))
            .arg(&image),
    )?;
    boot(&board, example, &image)
}

fn boot(board: &Board, example: &str, image: &Path) -> io::Result<()> {
    let args = board
        .qemu
        .args(board.cpus.len(), &board.memory_mib.to_string())
        .map_err(io::Error::other)?;
    let mut command = Command::new(board.qemu.executable);
    command.args(args);
    if example == "cache" {
        command.args(["-fw_cfg", "name=opt/moana/cache,string=moana-dma"]);
    }
    if example == "system_reset" {
        command.arg("-no-reboot");
    }
    checked(
        command
            .args(["-display", "none", "-monitor", "none", "-serial", "stdio", "-kernel"])
            .arg(image),
    )
}

fn target_directory(root: &Path) -> io::Result<PathBuf> {
    let output = cargo::command()
        .current_dir(root)
        .args(["metadata", "--format-version=1", "--no-deps"])
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other(String::from_utf8_lossy(&output.stderr).into_owned()));
    }
    let meta: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    meta["target_directory"]
        .as_str()
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::other("cargo metadata omitted the target directory"))
}

fn llvm_objcopy() -> io::Result<PathBuf> {
    let output =
        Command::new("rustc").args(["--print", "sysroot", "--print", "host-tuple"]).output()?;
    if output.status.success() {
        let text = String::from_utf8_lossy(&output.stdout);
        let mut lines = text.lines();
        if let (Some(sysroot), Some(host)) = (lines.next(), lines.next()) {
            let tool = Path::new(sysroot)
                .join("lib/rustlib")
                .join(host)
                .join("bin")
                .join(format!("llvm-objcopy{}", std::env::consts::EXE_SUFFIX));
            if tool.is_file() {
                return Ok(tool);
            }
        }
    }
    Ok("llvm-objcopy".into())
}

fn checked(command: &mut Command) -> io::Result<()> {
    let status = command.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("{} exited with {status}", command.get_program().display())))
    }
}
