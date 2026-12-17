# Moana

Moana 是一个用 Rust 编写的 AArch64 多内核单核心微内核，面向嵌入式硬实时系统。每个处理器核运行独立的内核实例，管理本核的线程调度、内核对象和地址空间。跨核任务通过共享内存交换数据，并用核间通知协调处理。

加载器为各核装载内核和根任务。内核通过能力控制用户程序对内存、线程和中断等资源的访问。用户程序通过 `moana_std` 配置地址空间、创建线程、交换 IPC 消息和管理调度预算。

## 在 QEMU 上运行

准备 Git、Rustup 和 QEMU 10.2 或更新版本。确保 `qemu-system-aarch64` 可从 `PATH` 找到。仓库固定 Rust nightly 版本、组件和裸机目标。[rust-toolchain.toml](rust-toolchain.toml)

```sh
git clone https://github.com/hengtianzhang/moana.git
cd moana
cargo xtask example
```

默认在单核 Cortex-A53 上运行 `hello`。串口输出 `CPU0: Hello, Moana!` 后，示例关闭虚拟机。[hello 源码](examples/qexample/src/main.rs)

用 `--list` 查看示例名称和说明，用 `--example <NAME>` 选择示例，用 `--target <TARGET>` 切换 QEMU 目标。目标选项见命令帮助。

```sh
cargo xtask example --list
cargo xtask example --help
```

示例作为根任务运行。源码按主题组织，文件开头的注释说明示例用途。[示例源码](examples/qexample/src/bin/)

## 创建独立工程

用 Rust nightly 从 crates.io 安装 `cargo-moana`。如果本机还没有 nightly，可以先运行 `rustup toolchain install nightly`。

```sh
cargo +nightly install cargo-moana
```

### 普通工程

```sh
cargo moana new my-project
cd my-project
cargo xtask build
```

普通工程包含加载器、内核、根任务和两个应用入口。`cargo xtask build` 生成嵌有内核包和应用包的加载器 ELF。生成工程的 README 记录产物路径和启动顺序。

### 示例工程

```sh
cargo moana new moana-demo --example
cd moana-demo
cargo xtask run --list
cargo xtask run
```

示例工程包含 QEMU 示例和共用的运行时。`run` 在创建工程时选定的目标上运行 `hello`，也可通过 `--example` 和 `--target` 选择本次运行的示例和目标。创建工程时可通过 `--local <PATH>` 使用本地 Moana 源码。[cargo-moana 使用说明](tools/cargo-moana/README.md)

## 1.x 兼容性

- **源码 API**。`moana_std` 的公开文档接口，以及生成工程使用的公开内核和加载器配置接口，在 1.x 内保持向后兼容。更新依赖后，可用新版要求的工具链重新构建现有源码。
- **用户态 ABI**。`moa_uapi` 定义的系统调用、能力操作、IPC 和根任务启动 ABI 在 1.x 内保持向后兼容。升级内核和配套加载器后，已有的 1.x 用户镜像可以继续使用，无需重新编译。目标硬件、启用的 CPU 能力和部署配置须仍满足该镜像的要求。应用使用新增接口时，运行它的内核须支持这些接口。
- **生成工程**。升级时统一更新内核、加载器和构建依赖，重新打包部署。板型配置和生成脚本随工程源码管理。需要采用新版模板时，可用同一板型生成参考工程，再合并项目自己的配置。加载器与内核之间的交接协议随配套版本演进。

## 仓库结构

| 路径 | 内容 |
| --- | --- |
| `moana/` | 微内核，包含能力管理、线程调度、IPC 和虚拟内存。 |
| `moana_ldr/` | 启动加载器，按核装载内核与根任务。 |
| `moana_std/` | 用户态运行库与系统调用接口。 |
| `examples/` | QEMU 示例及共用的串口运行时和辅助库。 |
| `crates/`、`macros/` | 共享库和过程宏。 |
| `tools/` | 构建、链接、工程生成和 QEMU 支持工具。 |

## 开发

在仓库根目录运行完整检查。

```sh
cargo xtask verify
```

`verify` 按下表顺序运行各项任务。编译和文档生成统一使用 Release。

| 命令 | 作用 |
| --- | --- |
| `cargo xtask fmt` | 格式化工作区。 |
| `cargo xtask build` | 构建宿主工作区及两个 AArch64 裸机目标。 |
| `cargo xtask clippy` | 检查宿主工作区及两个 AArch64 裸机目标。 |
| `cargo xtask test` | 运行宿主测试。 |
| `cargo xtask doc` | 生成宿主及两个 AArch64 裸机目标的文档。 |

内核和加载器使用 `aarch64-unknown-none-softfloat`，用户程序使用 `aarch64-unknown-none`。加 `--verbose` 可查看完整命令输出。[仓库开发约定](AGENTS.md)

## 发布

在仓库根目录用 dry run 打包工作区内可发布的 crate，并从归档进行 Release 编译验证。

```sh
cargo xtask publish --dry-run
```

配置 crates.io 凭据后，运行 `cargo xtask publish --wait` 正式发布。命令按依赖顺序上传，跳过已发布的版本，最后发布 `cargo-moana`。`--wait` 在遇到限流时等待并重试。发布中断后可重新运行同一条命令续跑。

## 许可证

Moana 使用 Apache License 2.0。[LICENSE](LICENSE)
