# Moana QEMU 示例

每个示例都作为 Moana 根任务在 QEMU 上运行。需要 QEMU 10.2 或更新版本，
并能从 PATH 找到 `qemu-system-aarch64`。`rust-toolchain.toml` 固定项目使用的 Rust 工具链。

## 运行示例

```sh
cargo xtask run
cargo xtask run --list
cargo xtask run --example bootinfo
```

默认运行 `hello`，启动后每个核会在串口打印 `Hello, Moana!`。
`-l`（`--list`）按分类列出全部示例，`-e`（`--example`）按名称选择要运行的示例。

## 选择 QEMU 目标

用 `-t` 或 `--target` 切换目标。`ipi` 可以在双核 A53 上演示核间通知。

```sh
cargo xtask run -t a53 -e ipi
```

| 目标 | CPU | 核数 |
| --- | --- | ---: |
| `a53-up` | Cortex-A53 | 1 |
| `a53` | Cortex-A53 | 2 |
| `a72` | Cortex-A72 | 4 |
| `a76` | Cortex-A76 | 8 |

目标名可使用表中的短名或 `qemu-virt-cortex-a53-up` 这样的完整名称。
省略 `-t` 时使用生成工程时选定的目标。生成时默认选择 `a53-up`。
浅睡和深睡示例使用 `a53-up`，跨核共享内存和 CPU 热插拔示例需要多核目标。

## 查看示例源码

| 路径 | 内容 |
| --- | --- |
| `user/src/main.rs` | `hello` 的入口 |
| `user/src/bin/` | 按分类组织的其他示例 |
| `user/Cargo.toml` | 示例名称与入口文件的对应关系 |
| `crates/qruntime/`、`crates/qsupport/` | 共用的串口运行时和配置辅助库 |
| `kernel/src/bin/`、`loader/src/bin/` | 各 QEMU 目标的内核和加载器入口 |
| `xtask/targets.json` | 默认目标、编译选项和 QEMU 参数 |

## 构建产物和日志

`run` 依次构建所选示例和内核、生成启动包、构建带包的加载器，再让 QEMU 直接加载
loader ELF。裸机构建使用 Release 和目标的编译选项，从源码构建 `core`，
内核使用 `panic = "immediate-abort"`。

默认产物保存在 `target/moana/<target>/<example>/`。其中 `build/` 存放 ELF，
`logs/` 存放构建日志。同一目标的示例共用 `target/moana/<target>/build-cache/`，
各自保留带有对应启动包的 loader ELF。

加 `-v` 或 `--verbose` 可以在终端查看完整构建输出和实际执行的 QEMU 命令。
