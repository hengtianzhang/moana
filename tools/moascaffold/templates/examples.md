# Moana QEMU 示例

每个示例都作为 Moana 根任务在 QEMU 上运行。准备 Rustup 和 QEMU 10.2 或更新版本，
并确保 `qemu-system-aarch64` 可从 `PATH` 找到。工程使用固定的 Rust 工具链。[rust-toolchain.toml](rust-toolchain.toml)

## 运行示例

```sh
cargo xtask run
cargo xtask run --list
cargo xtask run --help
```

默认运行 `hello`。每个核在串口打印 `Hello, Moana!` 后，示例关闭虚拟机。
`-l`（`--list`）按分类列出示例名称和说明。用 `-e`（`--example <NAME>`）选择要运行的示例。

## 选择 QEMU 目标

默认使用创建工程时选定的目标。用 `-t`（`--target <TARGET>`）切换工程内的目标，可用短名或完整名称。
`xtask/targets.json` 记录本工程可用的目标及其配置。需要特定核数或 CPU 能力的示例，应按示例说明选择目标。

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

`run` 使用 Release 构建所选示例和内核，将启动包嵌入加载器，再由 QEMU 加载生成的 ELF。

使用 Cargo 默认的 `target/` 目录时，启动包、ELF 和日志按目标与示例保存在
`target/moana/<target>/<example>/`。其中 `build/` 存放 ELF，`logs/` 存放日志。
各次运行使用 `target/moana/build-cache/` 作为 Cargo 构建缓存目录。

加 `-v` 或 `--verbose` 可以在终端查看完整构建输出和实际执行的 QEMU 命令。
