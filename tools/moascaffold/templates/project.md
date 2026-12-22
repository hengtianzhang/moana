# Moana 项目

本工程面向 `@TARGET@`，包含加载器、内核、根任务和两个应用。

## 第一次构建

```sh
cargo xtask build
```

构建完成后，用 `target/@LOADER_TARGET@/release/loader` 部署。
这是嵌入启动包的加载器 ELF。本文的产物路径以 Cargo 默认的 `target/` 为准。

`rust-toolchain.toml` 固定工具链和所需组件。构建与检查使用 Release。
裸机构建使用板型编译选项并从源码构建 `core`，内核使用 `panic = "immediate-abort"`。

## 工程结构

```text
.
├── kernel/
├── loader/src/main.rs
├── user/
│   ├── root/src/main.rs
│   └── apps/src/bin/
│       ├── app1.rs
│       └── app2.rs
└── xtask/src/
    ├── main.rs
    ├── package.rs
    └── targets.rs
```

- 每个核心组有独立的内核入口和 `KernelConfig`。`xtask/src/targets.rs` 保存各镜像的构建目标、编译选项和 CPU 归属。
- `user/root/src/main.rs` 是根任务入口。`user/apps/src/bin/` 中的每个文件是一个独立应用入口。
- `xtask/src/main.rs` 定义构建步骤和要打包的应用。`xtask/src/package.rs` 负责写入启动包。

内核入口文件如下。

@KERNEL_SOURCES@

## 启动包

`build` 依次构建宿主工作区、应用、共用根任务和各核心组的内核，再生成两个 CPIO `newc` 包。
最后构建加载器，将两份包嵌入 loader ELF。

| 产物 | 内容 |
| --- | --- |
| `target/moana/kernel.pkg` | 各核心组的内核 ELF、`elf/root`，以及各核的 `kernel/cpuN` 和 `root_task/cpuN` 链接 |
| `target/moana/app.pkg` | `elf/app1` 和 `elf/app2` |

`BOOT_RESOURCES.ram` 存放应用包，须与私有 RAM、共享 RAM 和设备区间互不重叠。
剩余完整页归 `BOOT_RESOURCES.remaining_cpu` 指定的核。
根任务从 `RootBootInfo.app_package` 取得包的物理区间。

@BOARD_NOTES@
## 日常开发

| 命令 | 作用 |
| --- | --- |
| `cargo xtask fmt` | 格式化工作区。加 `-a` 或 `--all-files` 也会格式化模块树之外的 Rust 文件。 |
| `cargo xtask build` | 构建工作区并生成带启动包的 loader ELF。 |
| `cargo xtask clippy` | 检查宿主工作区，并按各镜像的 AArch64 裸机配置检查代码。 |
| `cargo xtask test` | 在宿主运行工作区测试。 |
| `cargo xtask doc` | 生成宿主文档及裸机内核、加载器和用户程序的文档。 |
| `cargo xtask verify` | 依次运行 `fmt`、`build`、`clippy`、`test`、`doc`。 |

默认输出按步骤显示进度，完整日志位于 `target/xtask/`。加 `-v` 或 `--verbose` 可直接查看命令输出。
