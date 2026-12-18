# cargo-moana

`cargo-moana` 是用于创建 Moana 工程和 QEMU 示例工程的 Cargo 子命令。

## 安装

使用 Rust nightly 从 crates.io 安装 `cargo-moana`。

```sh
cargo +nightly install cargo-moana
```

如果尚未安装 nightly，可先运行 `rustup toolchain install nightly`。
安装后可用 `cargo moana new --help` 查看创建选项。

## 创建普通工程

```sh
cargo moana new my-project
cd my-project
cargo xtask build
```

普通工程包含 `kernel/`、`loader/`、`user/root/`、`user/apps/` 和 `xtask/`。
创建时选定部署目标。`cargo xtask build` 生成嵌有内核包和应用包的加载器 ELF。
可以从根任务和应用入口开始编写项目逻辑。生成的 `README.md` 记录构建命令、产物路径和启动顺序。

## 创建示例工程

```sh
cargo moana new demo --example
cd demo
cargo xtask run --list
cargo xtask run
```

示例工程包含 QEMU 示例、共用的运行时和辅助库，以及生成时可构建的 QEMU 目标配置。
`run` 使用创建时选定的目标启动 `hello`。用 `--example <NAME>` 选择示例，用 `--target <TARGET>` 切换工程内的目标。
运行示例需要 QEMU 10.2 或更新版本，并能从 `PATH` 找到 `qemu-system-aarch64`。

## 创建选项

`cargo moana new <PATH>` 接受尚不存在的路径或已有的空目录。

| 选项 | 作用 |
| --- | --- |
| `-e`、`--example` | 创建 QEMU 示例工程。省略时创建普通工程。 |
| `-t <TARGET>`、`--target <TARGET>` | 设置普通工程的板型或示例工程的默认运行目标。默认值为 `a53-up`。 |
| `-L <PATH>`、`--local <PATH>` | 从指定 Moana 源码仓库引用依赖。省略时使用 crates.io 上的 Moana crates。 |
| `-n`、`--no-git` | 跳过 Git 初始化。默认创建 Git 仓库，初始分支为 `main`。 |

QEMU 目标支持短名和完整名称。两类工程都带有 `rust-toolchain.toml` 和 `rustfmt.toml`，普通工程还带有 `clippy.toml`。
创建时会在新工程根目录执行 `cargo fmt`，格式化失败时创建命令返回错误。
