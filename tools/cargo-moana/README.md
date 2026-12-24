# cargo-moana

Create standalone Rust workspaces for [Moana](https://github.com/hengtianzhang/moana), an AArch64
microkernel that runs one kernel instance per core.

`cargo moana new` generates the project, including the Rust source for its `cargo xtask` commands.
You can change how your project builds, packages and checks its images without modifying Moana.

| Goal | Create a workspace | Inside the workspace |
| --- | --- | --- |
| [Run an eight-core QEMU example](#run-a-multicore-example) | `cargo moana new demo --example --target a76` | `cargo xtask run --example shared_memory` |
| [Build an application](#create-an-application-project) | `cargo moana new my-project` | `cargo xtask build` |
| [Build for RK3399](#target-an-rk3399-board) | `cargo moana new my-rk3399 --target rk3399` | `cargo xtask build` |

By default, Cargo fetches Moana dependencies from crates.io. You can start without cloning the
Moana repository.

## Install

Use rustup to install Rust nightly if needed. The generator uses Git by default. Pass `--no-git`
to skip repository initialization.

```sh
rustup toolchain install nightly
cargo +nightly install cargo-moana
cargo moana new --help
```

## Run a multicore example

Install QEMU 10.2 or later and make sure `qemu-system-aarch64` is on your `PATH`.
Choose `a76` for eight Cortex-A76 cores. The default target, `a53-up`, has only one core,
and this example needs at least two.

```sh
cargo moana new demo --example --target a76
cd demo
cargo xtask run --example shared_memory
```

Each core writes a value to shared RAM and signals the next core. Look for the last core
signaling the first. Other cores may print between these lines.

```text
CPU7: Wrote 0x1007 to shared RAM; notify CPU0 with SGI 14
CPU0: Received the interrupt and read CPU7's value 0x1007 from RAM
```

Open `user/src/bin/memory/shared_memory.rs` to follow the exchange. Then switch to two Cortex-A53
cores for one run. CPU0 now reads `0x1001` from CPU1.

```sh
cargo xtask run --target a53 --example shared_memory
cargo xtask run --list
```

Running `cargo xtask run` without arguments starts `hello` on the target chosen at creation.
The example workspace keeps the list of examples in `xtask/catalog.json`, QEMU configurations in
`xtask/targets.json` and the code that builds and runs an example in `xtask/src/example.rs`.

## Create an application project

From the directory where you keep your projects, run the following commands.

```sh
cargo moana new my-project
cd my-project
cargo xtask build
```

The build embeds `kernel.pkg` and `app.pkg` in a bootable loader ELF. The generated README gives
the output path and explains the boot sequence. The loader starts a kernel and root task on
each core. The starter root task loops in `cpu_relax()`. Your root task decides which packaged
applications to load and start.

| To change | Open |
| --- | --- |
| The root task that starts on each core | `user/root/src/main.rs` |
| Application code | `user/apps/src/bin/app1.rs` or `app2.rs` |
| Memory and device assignments | `loader/src/main.rs` |
| CPU groups, kernel images and compiler flags | `xtask/src/targets.rs` |
| Commands, build steps and application selection | `xtask/src/main.rs` |
| Archive layout and per-core boot image bindings | `xtask/src/package.rs` |

### Target an RK3399 board

An application workspace targets the board selected at creation. Create a separate workspace
for the RK3399 reference configuration.

```sh
cargo moana new my-rk3399 --target rk3399
cd my-rk3399
cargo xtask build
```

The loader uses one kernel image for CPU0–CPU3 (Cortex-A53) and another for CPU4–CPU5
(Cortex-A72). Each core runs its own instance. Before deploying, check the generated README
against your board's RAM reservations, firmware services and UART setup.

For a complete board project, see [Moana on the OK3399-C](https://github.com/hengtianzhang/moana-ok3399-c).
Its [board commands](https://github.com/hengtianzhang/moana-ok3399-c/blob/main/xtask/src/board.rs)
extend the generated workflow with firmware preparation, RAM boot and USB checks.
Those extensions require specific firmware and have only been tested on Apple Silicon macOS.

## Customize the build with xtask

In a generated workspace, `.cargo/config.toml` defines `cargo xtask` as an alias that runs the
local `xtask` crate in Release mode. Run `cargo xtask --help` to see this project's commands.

### Add an application to the boot package

Suppose your application project needs a third binary called `sensor`.

1. Copy `user/apps/src/bin/app1.rs` to `user/apps/src/bin/sensor.rs` and implement its entry point.
2. In `xtask/src/main.rs`, find `package::write_app` in `append_build`. Replace its file list with
   the following slice, keeping the output path and size limit unchanged.

   ```rust
   &[
       ("elf/app1", &user.join("app1")),
       ("elf/app2", &user.join("app2")),
       ("elf/sensor", &user.join("sensor")),
   ]
   ```

3. Run `cargo xtask build`. The build compiles the binaries and checks that `app.pkg` fits the
   reserved memory before embedding it in the loader. With Cargo's default output directory,
   the package is at `target/moana/app.pkg`.

This adds `elf/sensor` to the archive. To run it, implement the launch logic in the root task.
The kernel supplies the package's physical address range in `RootBootInfo.app_package`.

### Add a board command

For a board-specific operation such as deploying the loader, add a variant to the `Task` enum
in `xtask/src/main.rs` and handle it in `execute`. Keep the board logic in a module such as
`xtask/src/board.rs`. For example, a `Deploy` variant would give your team a `cargo xtask deploy`
command once you implement it. Check the `xtask` source into version control with the project.

## Options

`cargo moana new <PATH>` accepts a new path or an empty directory.

| Option | Effect |
| --- | --- |
| `-e`, `--example` | Generate a QEMU example project. The default is an application project. |
| `-t`, `--target <TARGET>` | Choose the application target or default QEMU target. Defaults to `a53-up`. |
| `-L`, `--local <PATH>` | Use a local Moana checkout for dependencies. The default source is crates.io. |
| `-n`, `--no-git` | Skip Git initialization. By default the generator creates a repository on branch `main`. |

QEMU targets accept short and full names, such as `a76` and `qemu-virt-cortex-a76`.
Use `rk3399` for an application project only.

Both project types include `rust-toolchain.toml` and `rustfmt.toml`. Application projects also
include `clippy.toml`. The generator runs `cargo fmt` in the new workspace and reports any
formatting failure.
