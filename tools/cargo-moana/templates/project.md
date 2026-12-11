# Moana 项目

本工程的部署目标是 `@TARGET@`。`loader/board.rs` 和 `kernel/board.rs` 保存板型配置。
`user/src/main.rs` 是根任务入口。

```sh
cargo xtask fmt
cargo xtask build
cargo xtask clippy
cargo xtask test
cargo xtask doc
cargo xtask verify
```

构建与检查均使用 Release。普通构建生成可链接的 ELF。部署时由项目提供启动包，
并在构建加载器时通过 `MOANA_KERNEL_PACKAGE` 和 `MOANA_APP_PACKAGE` 指定其路径。
如使用应用包，还须在加载器配置中留出容纳该包的共享 RAM。
