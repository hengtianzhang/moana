//! QEMU example commands shared by the repository and exported projects.

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, Error};
use std::path::{Path, PathBuf};
use std::process::Command;

use clap::Args;
use clap::builder::{PossibleValue, PossibleValuesParser, TypedValueParser};
use moaqemu::Qemu;
use moatargets::TargetId;
use moaterm::{Runner, Step};
use serde::{Deserialize, Serialize};

use crate::{cargo, package};

/// Shared command-line options for QEMU examples.
#[derive(Args, Debug)]
pub struct ExampleArgs {
    /// List all examples with their descriptions.
    #[arg(short, long)]
    list: bool,

    /// Example from the catalog.
    #[arg(short, long, default_value = "hello")]
    example: String,

    /// QEMU target.
    #[arg(short, long, value_parser = target_parser())]
    pub(crate) target: Option<TargetId>,
}

pub(crate) fn targets() -> impl Iterator<Item = TargetId> {
    TargetId::ALL.iter().copied().filter(|&id| Qemu::for_target(id).is_some())
}

pub(crate) fn short_target(id: TargetId) -> &'static str {
    id.name().strip_prefix("qemu-virt-cortex-").unwrap_or(id.name())
}

fn target_parser() -> impl TypedValueParser<Value = TargetId> {
    let values = targets().map(|id| PossibleValue::new(short_target(id)).alias(id.name()));
    PossibleValuesParser::new(values).try_map(|name| {
        targets()
            .find(|&id| name == short_target(id) || name == id.name())
            .ok_or_else(|| format!("unknown QEMU target {name:?}"))
    })
}

#[derive(Deserialize, Serialize)]
pub(crate) struct BuildTarget {
    pub(crate) target: String,
    pub(crate) flags: Vec<String>,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct PcieMsiRoute {
    pub(crate) device: u8,
    pub(crate) event: u16,
    pub(crate) cpu: u16,
}

impl PcieMsiRoute {
    pub(crate) const fn requester(&self) -> u16 {
        (self.device as u16) << 3
    }
}

#[derive(Deserialize, Serialize)]
pub(crate) struct PcieMsi {
    pub(crate) ecam: u64,
    pub(crate) mmio: u64,
    pub(crate) mmio_bytes: u64,
    pub(crate) its: u64,
    pub(crate) message_address: u64,
    pub(crate) owner: usize,
    pub(crate) routes: Vec<PcieMsiRoute>,
}

impl PcieMsi {
    fn guest_config(&self) -> String {
        let mut config =
            format!("{} {} {} {}\n", self.ecam, self.mmio, self.message_address, self.owner);
        for route in &self.routes {
            writeln!(config, "{} {} {}", route.requester(), route.event, route.cpu).unwrap();
        }
        config
    }
}

#[derive(Deserialize, Serialize)]
pub(crate) struct ExampleTarget {
    pub(crate) name: String,
    pub(crate) cpus: usize,
    pub(crate) executable: String,
    pub(crate) qemu_args: Vec<String>,
    pub(crate) pcie_msi: Option<PcieMsi>,
    pub(crate) kernel: BuildTarget,
    pub(crate) loader: BuildTarget,
    pub(crate) user: BuildTarget,
}

impl ExampleTarget {
    pub(crate) fn binary(&self, package: &str) -> String {
        format!("{package}-{}", self.name)
    }
}

#[derive(Deserialize, Serialize)]
pub(crate) struct ExampleConfig {
    pub(crate) default_target: String,
    pub(crate) targets: Vec<ExampleTarget>,
}

pub(crate) struct Workspace {
    pub(crate) root: PathBuf,
    pub(crate) user_assets: PathBuf,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct ExampleGroup {
    pub(crate) title: String,
    pub(crate) items: Vec<(String, String)>,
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
        self.artifacts.join(cargo::target_name(target)).join("release").join(name)
    }
}

pub(crate) fn execute(
    args: &ExampleArgs,
    verbose: bool,
    catalog: &[ExampleGroup],
    workspace: impl FnOnce() -> io::Result<Workspace>,
) -> bool {
    match try_execute(args, verbose, catalog, workspace) {
        Ok(success) => success,
        Err(error) => {
            eprintln!("error: {error}");
            false
        },
    }
}

fn try_execute(
    args: &ExampleArgs,
    verbose: bool,
    catalog: &[ExampleGroup],
    workspace: impl FnOnce() -> io::Result<Workspace>,
) -> io::Result<bool> {
    if args.list {
        for group in catalog {
            println!("{}", group.title);
            for (name, description) in &group.items {
                println!("  {name:<22} {description}");
            }
            println!();
        }
        return Ok(true);
    }
    let name = args.example.replace('-', "_");
    if !catalog.iter().flat_map(|group| &group.items).any(|(entry, _)| *entry == name) {
        return Err(Error::other(format!(
            "unknown example {:?}. Use --list to see the available examples.",
            args.example
        )));
    }
    let workspace = workspace()?;
    let config: ExampleConfig =
        serde_json::from_reader(File::open(workspace.root.join("xtask/targets.json"))?)?;
    let selected = match args.target {
        Some(id) => short_target(id),
        None => config.default_target.as_str(),
    };
    let target = config
        .targets
        .iter()
        .find(|target| target.name == selected)
        .ok_or_else(|| Error::other(format!("workspace has no QEMU target {selected:?}")))?;
    run(&workspace, target, &name, verbose)
}

fn run(
    workspace: &Workspace,
    target: &ExampleTarget,
    example: &str,
    verbose: bool,
) -> io::Result<bool> {
    let cpus = target.cpus;
    match example {
        "pcie_msi" if target.pcie_msi.is_none() => {
            return Err(Error::other("this example requires a QEMU GICv3 target"));
        },
        "shared_memory" | "cpu_hotplug" if cpus < 2 => {
            return Err(Error::other("this example needs at least two CPUs"));
        },
        "cpu_suspend_light" | "cpu_suspend_deep" if cpus != 1 => {
            return Err(Error::other("this example needs the single-core a53-up target"));
        },
        _ => {},
    }
    let root = &workspace.root;
    let output_root = cargo::target_directory(root)?.join("moana");
    let output = output_root.join(&target.name).join(example);
    fs::create_dir_all(&output)?;
    let artifacts = output.join("build");
    let logs = output.join("logs");
    let cache = output_root.join("build-cache");
    let build = Build { root, artifacts: &artifacts, cache: &cache };
    let mut user = build.binary("user", example);
    cargo::target(&mut user, &target.user.target, &target.user.flags);
    let pcie = target.pcie_msi.as_ref().filter(|_| example == "pcie_msi");
    if let Some(pcie) = pcie {
        user.env("MOANA_EXAMPLE_PCIE_MSI", pcie.guest_config());
    }

    let kernel_bin = target.binary("kernel");
    let mut kernel = build.binary("kernel", &kernel_bin);
    cargo::kernel(&mut kernel, &target.kernel.target, &target.kernel.flags);

    let kernel_pkg = output.join("kernel.pkg");
    let app_pkg = output.join("app.pkg");
    let loader_bin = target.binary("loader");
    let mut loader = build.binary("loader", &loader_bin);
    cargo::target(&mut loader, &target.loader.target, &target.loader.flags);
    // The loader build script tracks boot package inputs by board and example.
    loader
        .arg("--features")
        .arg(format!("board-{},example-{example}", target.name))
        .env("MOANA_KERNEL_PACKAGE", &kernel_pkg)
        .env("MOANA_APP_PACKAGE", &app_pkg);

    let image = build.artifact(&target.loader.target, &loader_bin);
    let mut emulator = qemu_command(target, example, &image, pcie);

    let kernel_elf = build.artifact(&target.kernel.target, &kernel_bin);
    let user_elf = build.artifact(&target.user.target, example);
    let fixture = workspace.user_assets.join("apppkg/message.txt");
    let with_app = example == "apppkg";
    let packages = Step::action("package", "boot", move || {
        package::write_kernel(
            &kernel_pkg,
            &[("kernel", &kernel_elf)],
            &user_elf,
            std::iter::repeat_n(0, cpus),
        )?;
        if with_app {
            package::write_app(&app_pkg, &[("message.txt", &fixture)], u64::MAX)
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

fn qemu_command(
    target: &ExampleTarget,
    example: &str,
    image: &Path,
    pcie: Option<&PcieMsi>,
) -> Command {
    let mut command = Command::new(&target.executable);
    command.args(&target.qemu_args);
    if let Some(pcie) = pcie {
        command.args(["-machine", "its=on"]);
        for route in &pcie.routes {
            command.args(["-device", &format!("edu,addr={:02x}.0", route.device)]);
        }
    }
    if example == "cache" {
        command.args(["-fw_cfg", "name=opt/moana/cache,string=moana-dma"]);
    }
    if example == "system_reset" {
        command.arg("-no-reboot");
    }
    command.args(["-display", "none", "-monitor", "none", "-serial", "stdio"]);
    command.arg("-kernel").arg(image);
    command
}

fn checked(command: &mut Command) -> io::Result<()> {
    let status = command.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::other(format!("{} exited with {status}", command.get_program().display())))
    }
}
