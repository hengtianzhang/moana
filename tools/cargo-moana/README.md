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
生成时选定板型，`cargo xtask build` 产出嵌有内核包和应用包的 loader ELF。
从根任务和两个应用的入口开始编写项目逻辑。生成的 `README.md` 记录构建命令、产物路径和启动顺序。

## 创建示例工程

```sh
cargo moana new demo -e -t a72
cd demo
cargo xtask run --list
cargo xtask run
cargo xtask run -t a53 -e ipi
```

示例工程包含全部 QEMU 示例、共用的运行时和辅助库，以及四种目标各自的内核和加载器配置。
上面的 `new -t a72` 将 A72 设为默认目标，`run` 会在 A72 上启动 `hello`。
`run -t a53 -e ipi` 为这一次运行选择双核 A53 和 `ipi` 示例。
运行示例需要 QEMU 10.2 或更新版本。

## 创建选项

`cargo moana new <PATH>` 接受尚不存在的路径或已有的空目录。

| 选项 | 作用 |
| --- | --- |
| `-e`、`--example` | 创建 QEMU 示例工程。省略时创建普通工程。 |
| `-t <TARGET>`、`--target <TARGET>` | 设置普通工程的板型或示例工程的默认运行目标。默认值为 `a53-up`。 |
| `-L <PATH>`、`--local <PATH>` | 从指定 Moana 源码仓库引用依赖。省略时使用 crates.io 上的 Moana crates。 |
| `-n`、`--no-git` | 跳过 Git 初始化。默认创建 Git 仓库，初始分支为 `main`。 |

目标可用 `a53-up`、`a53`、`a72`、`a76`，也可使用完整目标名，例如
`qemu-virt-cortex-a72`。两类工程都带有 `rust-toolchain.toml`，普通工程还带有
`rustfmt.toml` 和 `clippy.toml`。
