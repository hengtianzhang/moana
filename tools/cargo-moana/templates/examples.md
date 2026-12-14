# Moana QEMU 示例

`user/` 中是根任务示例，`crates/` 中是它们共用的串口运行时和配置辅助库。

```sh
cargo xtask run -l
cargo xtask run
cargo xtask run -e bootinfo
cargo xtask run --target a72 --example ipi
cargo xtask run --verbose
```

`-l` 或 `--list` 按分类列出全部示例。`-e` 或 `--example` 选择示例，默认执行 `hello`。
`-t` 或 `--target` 可切换到 `a53-up`、`a53`、`a72` 或 `a76`。
省略该选项时使用生成工程时选定的目标，生成时的默认值为 `a53-up`。
构建始终使用 Release。`run` 为三个裸机程序传入板型编译选项，从源码构建 `core`，
并为内核启用 `panic = "immediate-abort"`。QEMU 10.2 或更新版本直接加载加载器的 ELF。
同一板型的示例共用依赖编译缓存。每个示例独立缓存带有各自启动包的加载器 ELF。
构建日志保存在示例输出目录的 `logs/` 中。`--verbose` 显示完整构建输出和 QEMU 启动命令。

各目标的内核和加载器配置位于 `kernel/src/bin/` 和 `loader/src/bin/`。
休眠示例使用单核目标 `a53-up`，跨核共享内存和热插拔示例需要多核目标。
