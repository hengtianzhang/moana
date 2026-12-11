# cargo-moana

从当前仓库安装 Cargo 子命令。

```sh
cargo install --path tools/cargo-moana --locked
```

## 示例工程

```sh
cargo moana new /path/to/demo --example --local /path/to/moana
cd /path/to/demo
cargo xtask --list
cargo xtask run
cargo xtask run -e bootinfo
```

生成器复制仓库中的示例及其共用库。初始目录包含 `crates/qruntime`、`crates/qsupport`、
`loader`、`kernel`、`user` 和 `xtask`。示例名字和说明取自二进制清单与源码。

`-x` 是 `--example` 的短选项。可用 `--target a53`、`a53-up`、`a72` 或 `a76` 固定运行目标，
也接受目录中的完整目标名。省略时按示例选择目标。休眠示例需要可选单核的配置，
跨核通信和热插拔示例需要至少两个核。QEMU 需要 10.2 或更新版本。

## 项目工程

```sh
cargo moana new /path/to/project --target a72 --local /path/to/moana
cd /path/to/project
cargo xtask verify
```

项目包含 `loader`、`kernel`、`user` 和 `xtask`。项目必须选择目标，
生成器使用 `moatargets` 的构建计划校验目标。可以在 `loader/board.rs`、
`kernel/board.rs` 和 `user/src/main.rs` 修改配置及根任务。

项目提供仓库同样的 `fmt`、`build`、`clippy`、`test`、`doc` 和 `verify`。
部署流程由项目实现，加载器构建时接受 `MOANA_KERNEL_PACKAGE` 和 `MOANA_APP_PACKAGE`。

两类工程均带有仓库的 `rust-toolchain.toml`，项目工程还带有 `rustfmt.toml` 和 `clippy.toml`。
省略 `--local` 时，生成的依赖清单使用当前版本的 crates.io 包。
两类工程默认初始化 Git 仓库，初始分支为 `main`。可用 `-n` 或 `--no-git` 跳过初始化。
