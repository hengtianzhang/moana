# cargo-moana

从当前仓库安装 Cargo 子命令。

```sh
cargo install --path tools/cargo-moana --locked
```

## 示例工程

```sh
cargo moana new /path/to/demo -e --local /path/to/moana
cd /path/to/demo
cargo xtask run -l
cargo xtask run
cargo xtask run -e bootinfo
cargo xtask run -t a72 -e ipi
```

生成器复制仓库中的示例及其共用库。初始目录包含 `crates/qruntime`、`crates/qsupport`、
`loader`、`kernel`、`user` 和 `xtask`。示例名字和说明取自二进制清单与源码。

`-e` 是 `--example` 的短选项。默认目标为 `a53-up`，可用 `--target` 选择 `a53`、
`a53-up`、`a72` 或 `a76`，也接受完整目标名。生成后，`cargo xtask run` 可以用
`-t` 或 `--target` 切换目标。休眠示例使用 `a53-up`，跨核通信和热插拔示例可选
`-t a53`。QEMU 需要 10.2 或更新版本。

## 项目工程

```sh
cargo moana new /path/to/project --target a72 --local /path/to/moana
cd /path/to/project
cargo xtask verify
```

项目包含 `kernel`、`loader`、`user/root`、`user/apps` 和 `xtask`。默认目标为 `a53-up`，
生成器使用 `moatargets` 的构建计划校验目标。`user/root` 提供根任务，
`user/apps/src/bin/` 提供两个独立的用户程序。

项目提供仓库同样的 `fmt`、`build`、`clippy`、`test`、`doc` 和 `verify`。
`build` 生成包含内核和根任务的 `kernel.pkg`、包含两个应用的 `app.pkg`，
并将两份包嵌入 loader ELF。三个用户入口都默认空转，应用启动和部署流程由项目实现。

两类工程均带有仓库的 `rust-toolchain.toml`，项目工程还带有 `rustfmt.toml` 和 `clippy.toml`。
省略 `--local` 时，生成的依赖清单使用当前版本的 crates.io 包。
两类工程默认初始化 Git 仓库，初始分支为 `main`。可用 `-n` 或 `--no-git` 跳过初始化。
