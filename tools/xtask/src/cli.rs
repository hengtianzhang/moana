//! 命令行接口定义（基于 clap derive）。
//!
//! 这里只声明命令的形状；帮助文本用 `about`/`help` 显式给出英文，注释说明用途。
//! 所有编译类命令都只使用 release profile，因此没有 profile 选项。

use std::fmt;

use cargo_moana::ExampleArgs;
use clap::{Args, Parser, Subcommand};

/// 格式化参数，`fmt` 与 `verify` 共用。
#[derive(Clone, Copy, Args)]
pub(crate) struct FmtArgs {
    /// 遍历仓库逐个格式化全部 `.rs` 文件，覆盖模块树之外的源码，例如宏体内声明的模块。
    #[arg(
        long,
        short = 'a',
        help = "Format every .rs file in the repository, including files outside the module tree"
    )]
    pub(crate) all_files: bool,
}

/// crates.io 发布选项。
#[derive(Clone, Copy, Args)]
pub(crate) struct PublishArgs {
    /// 打包并验证工作区的可发布 crate，不上传。
    #[arg(short = 'n', long, help = "Package and verify crates without uploading")]
    pub(crate) dry_run: bool,
    /// 在服务端限流时等待并重试。
    #[arg(short, long, help = "Wait and retry when crates.io rate limits uploads")]
    pub(crate) wait: bool,
}

/// 所有子命令；声明顺序即 `--help` 中的展示顺序。
#[derive(Subcommand)]
pub(crate) enum Cmd {
    /// 格式化全部 workspace 成员，直接改写文件。
    #[command(about = "Format all workspace members")]
    Fmt(FmtArgs),
    /// 宿主编译一遍，再对每个交叉目标各编译一遍。
    #[command(about = "Build for the host and every cross target")]
    Build,
    /// 宿主与每个交叉目标各跑一遍 clippy。
    #[command(about = "Run clippy for the host and every cross target")]
    Clippy,
    /// 在宿主上运行测试。
    #[command(about = "Run tests on the host")]
    Test,
    /// 宿主与每个交叉目标各生成一遍文档。
    #[command(about = "Build docs for the host and every cross target")]
    Doc,
    /// 依次运行 fmt、build、clippy、test、doc；格式化参数与 `fmt` 相同。
    #[command(about = "Run fmt, build, clippy, test and doc in order")]
    Verify(FmtArgs),
    /// 构建并运行 QEMU 示例。
    #[command(about = "Run a QEMU example or list the available examples")]
    Example(ExampleArgs),
    /// 按工作区依赖顺序发布 crate 到 crates.io。
    #[command(about = "Publish workspace crates to crates.io")]
    Publish(PublishArgs),
}

impl fmt::Display for Cmd {
    /// 输出子命令名，与命令行上的写法一致。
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

/// 顶层命令。
#[derive(Parser)]
#[command(name = "xtask", bin_name = "cargo xtask", about = "moana build tasks")]
pub(crate) struct Cli {
    /// 显示每条命令的完整输出，而不是只显示一行进度。
    #[arg(long, short = 'v', global = true, help = "Show the full output of every command")]
    pub(crate) verbose: bool,
    /// 要执行的子命令。
    #[command(subcommand)]
    pub(crate) cmd: Cmd,
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::{Cli, Cmd};

    /// 解析命令行，返回格式化参数的 `all_files`；子命令不带格式化参数时返回 `None`。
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
