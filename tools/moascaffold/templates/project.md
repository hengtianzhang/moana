# Moana project

This project targets `@TARGET@` and includes a boot loader, kernel, root task and two applications.

## First build

```sh
cargo xtask build
```

Deploy `target/@LOADER_TARGET@/release/loader`, the loader ELF containing the boot packages.
Paths here assume Cargo's default `target/` directory.

`rust-toolchain.toml` pins the toolchain and required components. Builds and checks use Release.
Bare-metal builds apply board-specific compiler options and build `core` from source.
The kernel uses `panic = "immediate-abort"`.

## Project layout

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

- Each core group has its own kernel entry point and `KernelConfig`. See `xtask/src/targets.rs`
  for build targets, compiler options and CPU assignments for each image.
- The root task starts in `user/root/src/main.rs`. Each file in `user/apps/src/bin/` defines
  a separate application entry point.
- `xtask/src/main.rs` defines the build steps and selects the applications to package.
  `xtask/src/package.rs` writes the boot packages.

### Kernel entry points

@KERNEL_SOURCES@

## Boot packages

`build` builds the host workspace, applications, shared root task and each core group's kernel in
order. It creates two CPIO `newc` archives and embeds them in the loader ELF during the final build.

| Artifact | Contents |
| --- | --- |
| `target/moana/kernel.pkg` | A kernel ELF per core group, `elf/root` and per-core links `kernel/cpuN` and `root_task/cpuN` |
| `target/moana/app.pkg` | `elf/app1` and `elf/app2` |

`BOOT_RESOURCES.ram` holds the application package. It must be disjoint from private RAM, shared
RAM and device regions. The core named by `BOOT_RESOURCES.remaining_cpu` receives the remaining
whole pages. The root task reads the package's physical range from `RootBootInfo.app_package`.

@BOARD_NOTES@
## Development

| Command | Purpose |
| --- | --- |
| `cargo xtask fmt` | Format the workspace. Add `-a` or `--all-files` to include Rust sources outside the module tree. |
| `cargo xtask build` | Build the workspace and embed the boot packages in the loader ELF. |
| `cargo xtask clippy` | Lint the host workspace and each image with its AArch64 bare-metal configuration. |
| `cargo xtask test` | Run workspace tests on the host. |
| `cargo xtask doc` | Generate host documentation and target documentation for the kernel, loader and user programs. |
| `cargo xtask verify` | Run `fmt`, `build`, `clippy`, `test` and `doc` in order. |

The default output shows progress by step. Find complete logs under `target/xtask/` or use
`-v` or `--verbose` to see the full command output.
