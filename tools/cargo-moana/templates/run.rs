//! 构建并在 QEMU 中运行导出的示例。

mod cargo;
mod catalog;
mod package;
mod targets;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::{fs, io};

use clap::{Parser, Subcommand};
use moaqemu::Qemu;
use moatargets::TargetId;
use moaterm::{Runner, Step};

use crate::catalog::{EXAMPLES, TARGET};
use crate::targets::{
    KERNEL_RUSTFLAGS, KERNEL_TARGET, LOADER_RUSTFLAGS, LOADER_TARGET, USER_RUSTFLAGS, USER_TARGET,
};

#[derive(Parser)]
#[command(bin_name = "cargo xtask", arg_required_else_help = true)]
struct Cli {
    /// Show full build output and the QEMU command.
    #[arg(short, long, global = true)]
    verbose: bool,

    #[command(subcommand)]
    task: Task,
}

#[derive(Subcommand)]
enum Task {
    /// Run a QEMU example or list the available examples.
    Run {
        /// List examples with their descriptions.
        #[arg(short, long)]
        list: bool,

        /// Example from the catalog.
        #[arg(short, long, default_value = "hello")]
        example: String,
    },
}

struct Build<'a> {
    root: &'a Path,
    artifacts: &'a Path,
    cache: &'a Path,
}

impl Build<'_> {
    fn binary(&self, package: &str, binary: &str) -> Command {
        let mut command = cargo::command();
        command
            .current_dir(self.root)
            .args(["build", "--release", "-p", package, "--bin", binary])
            .arg("--target-dir")
            .arg(self.artifacts)
            .env("CARGO_BUILD_BUILD_DIR", self.cache);
        command
    }

    fn artifact(&self, target: &str, name: &str) -> PathBuf {
        self.artifacts.join(target).join("release").join(name)
    }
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
    let Task::Run { list, example } = cli.task;
    if list {
        for (category, items) in EXAMPLES {
            println!("{category}");
            for (name, description) in *items {
                println!("  {name:<22} {description}");
            }
            println!();
        }
        return Ok(true);
    }
    let name = example.replace('-', "_");
    if !EXAMPLES.iter().flat_map(|(_, items)| *items).any(|(entry, _)| *entry == name) {
        return Err(io::Error::other(format!(
            "unknown example {example:?}. Use `cargo xtask run --list`."
        )));
    }
    let target =
        TargetId::find(TARGET).ok_or_else(|| io::Error::other("unknown configured target"))?;
    run(target, &name, cli.verbose)
}

fn run(target: TargetId, example: &str, verbose: bool) -> io::Result<bool> {
    let qemu = Qemu::for_target(target).ok_or_else(|| io::Error::other("unknown QEMU target"))?;
    let cpus = qemu.cpus.default;
    match example {
        "shared_memory" | "cpu_hotplug" if cpus < 2 => {
            return Err(io::Error::other("this example needs at least two CPUs"));
        },
        "cpu_suspend_light" | "cpu_suspend_deep" if cpus != 1 => {
            return Err(io::Error::other("this example needs the single-core a53-up target"));
        },
        _ => {},
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").canonicalize()?;
    let board_dir = cargo::target_directory(&root)?.join("moana").join(target.name());
    let output = board_dir.join(example);
    fs::create_dir_all(&output)?;
    let artifacts = output.join("build");
    let logs = output.join("logs");
    let cache = board_dir.join("build-cache");
    let build = Build { root: &root, artifacts: &artifacts, cache: &cache };
    let mut user = build.binary("user", example);
    cargo::target(&mut user, USER_TARGET, USER_RUSTFLAGS);

    let mut kernel = build.binary("kernel", "kernel");
    cargo::kernel(&mut kernel, KERNEL_TARGET, KERNEL_RUSTFLAGS);

    let kernel_pkg = output.join("kernel.pkg");
    let app_pkg = output.join("app.pkg");
    let mut loader = build.binary("loader", "loader");
    cargo::target(&mut loader, LOADER_TARGET, LOADER_RUSTFLAGS);
    // 每个用例单独记录加载器的启动包输入。
    loader
        .arg("--features")
        .arg(format!("example-{example}"))
        .env("MOANA_KERNEL_PACKAGE", &kernel_pkg)
        .env("MOANA_APP_PACKAGE", &app_pkg);

    let image = build.artifact(LOADER_TARGET, "loader");
    let mut emulator = qemu_command(&qemu, example, &image)?;

    let kernel_elf = build.artifact(KERNEL_TARGET, "kernel");
    let user_elf = build.artifact(USER_TARGET, example);
    let with_app = example == "apppkg";
    let packages = Step::action("package", "boot", move || {
        package::write_kernel(&kernel_pkg, &kernel_elf, &user_elf, cpus)?;
        if with_app {
            package::write_app(
                &app_pkg,
                &[("message.txt", &root.join("user/assets/apppkg/message.txt"))],
                u64::MAX,
            )
        } else {
            package::write_if_changed(&app_pkg, &[])
        }
    });

    let report = Runner::new("moana run", logs, verbose).run(vec![
        Step::new("build", "user", user),
        Step::new("build", "kernel", kernel),
        packages,
        Step::new("build", "loader", loader),
    ])?;
    if !report.success() {
        return Ok(false);
    }
    if verbose {
        eprintln!("{emulator:?}");
    }
    checked(&mut emulator)?;
    Ok(true)
}

fn qemu_command(qemu: &Qemu, example: &str, image: &Path) -> io::Result<Command> {
    let args = qemu
        .args(qemu.cpus.default, &qemu.memory_mib.default.to_string())
        .map_err(io::Error::other)?;
    let mut command = Command::new(qemu.executable);
    command.args(args);
    if example == "cache" {
        command.args(["-fw_cfg", "name=opt/moana/cache,string=moana-dma"]);
    }
    if example == "system_reset" {
        command.arg("-no-reboot");
    }
    command
        .args(["-display", "none", "-monitor", "none", "-serial", "stdio", "-kernel"])
        .arg(image);
    Ok(command)
}

fn checked(command: &mut Command) -> io::Result<()> {
    let status = command.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("{} exited with {status}", command.get_program().display())))
    }
}
