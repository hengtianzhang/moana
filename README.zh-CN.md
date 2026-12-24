# Moana

[English](README.md) · **简体中文**

Moana 是一个用 Rust 编写的 AArch64 微内核，面向有硬实时要求的嵌入式系统。

**每个处理器核都运行独立的内核实例。** 每个实例负责本核的线程调度，管理本核的内核对象和地址空间。跨核任务通过共享内存交换数据，通过核间中断通知对方。

[在 QEMU 上运行](#在-qemu-上运行) · [探索示例](#探索示例) · [创建独立工程](#创建独立工程) · [兼容性](#兼容性)

## 在 QEMU 上运行

启动八个 Cortex-A76 核心，观察 CPU7 如何把一个数传给 CPU0。准备好 Git、rustup 和 QEMU 10.2 或更新版本，确保能从 `PATH` 找到 `qemu-system-aarch64`。仓库[固定了 Rust 工具链和裸机目标](rust-toolchain.toml)。

```sh
git clone https://github.com/hengtianzhang/moana.git
cd moana
cargo xtask example --target a76 --example shared_memory
```

每个核把 `0x1000 + 核号` 写入共享 RAM 中自己的槽位，然后通知下一个核。在串口输出中找到下面两行。其他核的输出可能穿插在两行之间。

```text
CPU7: Wrote 0x1007 to shared RAM; notify CPU0 with SGI 14
CPU0: Received the interrupt and read CPU7's value 0x1007 from RAM
```

核间中断（SGI 14）通知 CPU0 何时读取，数值本身存放在共享 RAM 中。[查看这次交换的 Rust 实现](examples/qexample/src/bin/memory/shared_memory.rs)。

换成两个 Cortex-A53 核心运行同一个示例。猜猜这次 CPU0 会读到什么？

```sh
cargo xtask example --target a53 --example shared_memory
```

双核配置下，通知 CPU0 的是 CPU1，所以 CPU0 读到的是 `0x1001`。

## 探索示例

加载器为每个核装载内核和用户态根任务。每个示例都作为根任务运行，通过 [`moana_std`](moana_std/) 使用能力控制对内存、线程和中断等资源的访问。

| 示例 | 观察内容 |
| --- | --- |
| [`ipi`](examples/qexample/src/bin/exceptions/ipi.rs) | 向一个核定向发送中断，或向所有核广播。 |
| [`sched_budget`](examples/qexample/src/bin/threads/sched_budget.rs) | 对比三种调度策略下的实际经过时间与 CPU 用时。 |
| [`fault_handler`](examples/qexample/src/bin/exceptions/fault_handler.rs) | 监督工作线程，区分故障消息与普通 IPC。 |

用 `--example` 选择示例，用 `--target` 切换 QEMU 配置。可以按主题浏览[示例源码](examples/qexample/src/bin/)，也可以在仓库根目录列出示例并查看帮助。

```sh
cargo xtask example --list
cargo xtask example --help
```

不带参数运行 `cargo xtask example` 时，默认在单核 Cortex-A53 上运行 [`hello`](examples/qexample/src/main.rs)。串口输出 `CPU0: Hello, Moana!` 后，示例关闭虚拟机。

如果示例运行失败，欢迎[提交 Issue](https://github.com/hengtianzhang/moana/issues/new)，附上主机系统、QEMU 版本、运行命令和第一条错误信息。

## 在 RK3399 上运行 Moana

独立的 RK3399 工程已在 OK3399-C 的全部六个核上运行 Moana，包括四个 Cortex-A53 核和两个 Cortex-A72 核。板型配置、固件和应用由该工程单独维护。

这里的 QEMU 示例用于验证功能，时序保证需要结合目标硬件和具体负载分析。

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

## 兼容性

架构演进阶段优先保证架构合理和接口简洁。

- **源码 API**。`moana_std` 的公开文档接口在 1.x 内保持向后兼容。内核和加载器的板型配置接口允许调整，升级时可能需要同步修改配置。
- **用户态 ABI**。允许必要的 ABI 演进，尽量保持已有字段偏移、操作编号、调用约定和语义。兼容方案须权衡运行期开销和维护成本。部署时，用户镜像须与内核支持的 ABI 匹配。
- **生成工程**。升级时统一更新内核、加载器和构建依赖，重新打包部署。板型配置和生成脚本随工程源码管理。需要采用新版模板时，可用同一板型生成参考工程，再合并项目自己的配置。加载器与内核之间的交接协议随配套版本演进。

形成生产部署和存量应用后，严格冻结面向生产发布的用户态 ABI。

## 仓库结构

| 路径 | 内容 |
| --- | --- |
| [`moana/`](moana/) | 微内核，包含能力管理、线程调度、IPC 和虚拟内存。 |
| [`moana_ldr/`](moana_ldr/) | 启动加载器，按核装载内核与根任务。 |
| [`moana_std/`](moana_std/) | 用户态运行库与系统调用接口。 |
| [`examples/`](examples/) | QEMU 示例及共用的串口运行时和辅助库。 |
| [`crates/`](crates/)、[`macros/`](macros/) | 共享库和过程宏。 |
| [`tools/`](tools/) | 构建、链接、工程生成和 QEMU 支持工具。 |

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
