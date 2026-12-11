# Moana QEMU 示例

`user/` 中是根任务示例，`crates/` 中是它们共用的串口运行时和配置辅助库。

```sh
cargo xtask --list
cargo xtask run
cargo xtask run --example bootinfo
```

`run` 默认执行 `hello`，使用生成工程时选定的 QEMU 目标。默认目标为 `a53-up`。
构建始终使用 Release。请安装 QEMU 10.2 或更新版本及 `llvm-objcopy`。
