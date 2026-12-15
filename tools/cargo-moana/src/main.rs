//! 创建独立的 Moana workspace。

use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::builder::{PossibleValue, PossibleValuesParser, TypedValueParser};
use clap::{Arg, Args, Command, CommandFactory, FromArgMatches, Parser, Subcommand};
use moascaffold::{Assets, Kind, create};
use moatargets::TargetId;

include!(concat!(env!("OUT_DIR"), "/assets.rs"));

#[derive(Subcommand)]
enum Task {
    /// 创建 Moana 项目
    New {
        /// 工程输出目录
        path: PathBuf,
        /// 生成 QEMU 示例工程
        #[arg(short, long)]
        example: bool,
        /// 部署目标
        #[arg(short, long, value_parser = target_parser(), default_value = DEFAULT_TARGET)]
        target: TargetId,
    },
}

#[derive(Args)]
struct MoanaArgs {
    /// 使用本地 Moana 源码
    #[arg(short = 'L', long, global = true)]
    local: Option<PathBuf>,

    /// 跳过 Git 初始化
    #[arg(short = 'n', long, global = true)]
    no_git: bool,

    #[command(subcommand)]
    task: Task,
}

#[derive(Parser)]
#[command(name = "cargo", bin_name = "cargo", version, propagate_version = true)]
enum Cargo {
    /// 创建 Moana 工程
    Moana(MoanaArgs),
}

const QEMU_PREFIX: &str = "qemu-virt-cortex-";
const DEFAULT_TARGET: &str = "a53-up";

// 示例数据由发布的命令行程序携带。仓库运行器打包时直接读取工作树。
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

fn localize_help(command: Command) -> Command {
    let command =
        if command.get_name() == "help" { command.about("查看命令帮助") } else { command };
    command
        .help_template("{about-with-newline}\n用法：{usage}\n\n{all-args}\n")
        .subcommand_help_heading("命令")
        .mut_args(localize_arg_help)
        .mut_subcommands(localize_help)
}

fn localize_arg_help(arg: Arg) -> Arg {
    let heading = if arg.get_index().is_some() { "参数" } else { "选项" };
    let arg = arg.help_heading(heading);
    match arg.get_id().as_str() {
        "help" => arg.help("显示帮助"),
        "version" => arg.help("显示版本"),
        "target" => {
            let values = arg
                .get_value_parser()
                .possible_values()
                .into_iter()
                .flatten()
                .filter(|value| !value.is_hide_set())
                .map(|value| value.get_name().to_owned())
                .collect::<Vec<_>>()
                .join("、");
            let help = arg.get_help().expect("target help");
            let help = format!("{help} [默认：{DEFAULT_TARGET}] [可选值：{values}]");
            arg.help(help).hide_default_value(true).hide_possible_values(true)
        },
        _ => arg,
    }
}

fn run() -> io::Result<()> {
    let mut command = Cargo::command();
    command.build();
    let matches = localize_help(command).get_matches();
    let Cargo::Moana(args) = Cargo::from_arg_matches(&matches).unwrap_or_else(|error| error.exit());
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
