# Moana 项目

本工程的部署目标是 `@TARGET@`。`loader/src/main.rs` 和 `kernel/src/main.rs` 保存板型配置。
`user/root/src/main.rs` 是根任务入口。`user/apps/src/bin/` 下的 `app1.rs` 和 `app2.rs`
是两个独立的用户程序。

```sh
cargo xtask fmt
cargo xtask build
cargo xtask clippy
cargo xtask test
cargo xtask doc
cargo xtask verify
```

构建与检查均使用 Release。`build` 先构建宿主工作区，再分别构建目标侧的应用、根任务、
内核和加载器。目标侧构建使用板型编译选项并从源码构建 `core`，
内核使用 `panic = "immediate-abort"`。

`cargo xtask build` 将内核和根任务打入 `target/moana/kernel.pkg`，将两个应用打入
`target/moana/app.pkg`，再把两份包嵌入 `target/<loader-target>/release/loader` ELF。
加载器把应用包放进共享 RAM，并通过启动信息将其物理区间交给根任务。
三个用户入口都默认空转，应用的加载和启动由项目在根任务中实现。部署和运行命令由项目按需实现。
