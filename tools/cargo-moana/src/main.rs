//! Create a standalone Moana workspace.

use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::builder::{PossibleValue, PossibleValuesParser, TypedValueParser};
use clap::{Args, Parser, Subcommand};
use moascaffold::{Assets, Kind, create};
use moatargets::TargetId;

include!(concat!(env!("OUT_DIR"), "/assets.rs"));

#[derive(Subcommand)]
enum Task {
    /// Create a Moana project
    New {
        /// Project directory
        path: PathBuf,
        /// Generate a QEMU example project
        #[arg(short, long)]
        example: bool,
        /// Deployment target
        #[arg(short, long, value_parser = target_parser(), default_value = DEFAULT_TARGET)]
        target: TargetId,
    },
}

#[derive(Args)]
struct MoanaArgs {
    /// Use a local Moana checkout
    #[arg(short = 'L', long, global = true)]
    local: Option<PathBuf>,

    /// Skip Git initialization
    #[arg(short = 'n', long, global = true)]
    no_git: bool,

    #[command(subcommand)]
    task: Task,
}

#[derive(Parser)]
#[command(name = "cargo", bin_name = "cargo", version, propagate_version = true)]
enum Cargo {
    /// Create a Moana project
    Moana(MoanaArgs),
}

const QEMU_PREFIX: &str = "qemu-virt-cortex-";
const DEFAULT_TARGET: &str = "a53-up";

// The published CLI embeds example assets. The repository runner reads the working tree.
const EXAMPLE_ASSETS: &[(&str, &[u8])] =
    &[("user/assets/apppkg/message.txt", include_bytes!("../assets/apppkg-message.txt"))];

fn target_parser() -> impl TypedValueParser<Value = TargetId> {
    let values = TargetId::ALL.iter().copied().map(|target| {
        let name = target.name();
        let value = match name.strip_prefix(QEMU_PREFIX) {
            Some(short) => PossibleValue::new(short).alias(name),
            None => PossibleValue::new(name),
        };
        value.hide(target.spec().build_plan().is_err())
    });
    PossibleValuesParser::new(values).try_map(|name| parse_target(&name))
}

fn parse_target(name: &str) -> Result<TargetId, String> {
    TargetId::find(name)
        .or_else(|| TargetId::find(&format!("{QEMU_PREFIX}{name}")))
        .ok_or_else(|| format!("unknown target {name:?}"))
}

fn run() -> io::Result<()> {
    let Cargo::Moana(args) = Cargo::parse();
    let Task::New { path, example, target } = args.task;
    let kind = if example { Kind::Examples(target) } else { Kind::Project(target) };
    let assets = Assets::embedded(FILES);
    create(&path, kind, args.local.as_deref(), !args.no_git, &assets, EXAMPLE_ASSETS)
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        },
    }
}
