# Moana

[![crates.io](https://img.shields.io/crates/v/cargo-moana.svg)](https://crates.io/crates/cargo-moana)
[![License Apache 2.0](https://img.shields.io/badge/license-Apache%202.0-blue.svg)](LICENSE)

**One core. One kernel.**

Moana is a Rust microkernel and development toolkit for building predictable multicore systems on AArch64 (ARM64). It targets embedded applications with hard real-time requirements.

- **One kernel instance per core.** Each core has private RAM and a local scheduler. Tasks on different cores exchange data through shared memory and signal each other with interprocessor interrupts.
- **Rust from boot to application.** Configure the loader and kernel in Rust, then use [`moana_std`](moana_std/) to write root tasks and applications.
- **Heterogeneous multicore support.** Build a kernel image for each CPU group with its own processor features and errata workarounds. On [RK3399](#moana-on-rk3399), two kernel images serve six cores.
- **Control over resources and CPU time.** Capabilities govern access to memory, threads and devices. Scheduling contexts let you set execution budgets and periods, and lend a caller's budget to a service.
- **A Cargo workflow you can change.** [Generate a standalone workspace](#start-a-project) with its own Rust `xtask` crate. Choose what goes into the boot image and add commands for your board alongside your application code.

[Architecture](#architecture) · [Run in QEMU](#run-in-qemu) · [Explore the examples](#explore-the-examples) · [Moana on RK3399](#moana-on-rk3399) · [Start a project](#start-a-project) · [Compatibility](#compatibility) · [Contributing](#contributing)

## Architecture

At boot, [`moana_ldr`](moana_ldr/) loads a kernel and a root task into each core's private RAM. Cores can use the same kernel image or different images for different CPU groups. Each instance schedules its own threads.

```text
                         +-------------------+
                         |     moana_ldr     |
                         +---------+---------+
                                   |
          +------------------------+------------------------+
          v                        v                        v
+-------------------+    +-------------------+    +-------------------+
|       Core 0      |    |       Core 1      |    |       Core N      |
|    Private RAM    |    |    Private RAM    |    |    Private RAM    |
+-------------------+    +-------------------+    +-------------------+
|     Root task     |    |     Root task     |    |     Root task     |
|     moana_std     |    |     moana_std     |    |     moana_std     |
|         v         |    |         v         |    |         v         |
|      Kernel 0     |    |      Kernel 1     |    |      Kernel N     |
|  Local scheduler  |    |  Local scheduler  |    |  Local scheduler  |
|    Capabilities   |    |    Capabilities   |    |    Capabilities   |
+-------------------+    +-------------------+    +-------------------+
          |                        |                        |
+---------+------------------------+------------------------+---------+
|              Shared memory + interprocessor interrupts              |
+---------------------------------------------------------------------+
```

After boot, each root task can use [`moana_std`](moana_std/) to create threads, assign CPU budgets and grant access to resources. Tasks on different cores communicate through explicitly shared memory and interprocessor interrupts.

**Watch six kernels come online.** On the [Forlinx OK3399-C](#moana-on-rk3399), five secondary cores acknowledge the handoff to their kernels before CPU0 enters its own. Each core then reports when its root task is ready.

![Six root tasks reaching Ready during an RK3399 boot](https://raw.githubusercontent.com/hengtianzhang/moana-ok3399-c/main/docs/boot.gif)

*Replay of the board's UART2 boot log. Events appear in their original order with timing compressed.*

## Run in QEMU

**How does CPU0 read a value from CPU7 if each runs its own kernel?** Try the eight-core Cortex-A76 example on your computer. No development board is required.

You need Git, rustup and QEMU 10.2 or later, with `qemu-system-aarch64` on your `PATH`. The repository [pins the Rust toolchain and bare-metal targets](rust-toolchain.toml).

```sh
git clone https://github.com/hengtianzhang/moana.git
cd moana
cargo xtask example --target a76 --example shared_memory
```

The cores form a ring. Each writes `0x1000 + cpu_id` to its own slot in shared RAM and signals the next core. CPU7 closes the ring by signaling CPU0. Look for these two lines in the console output. Other cores may print between them.

```text
CPU7: Wrote 0x1007 to shared RAM; notify CPU0 with SGI 14
CPU0: Received the interrupt and read CPU7's value 0x1007 from RAM
```

[Follow the exchange in Rust](examples/qexample/src/bin/memory/shared_memory.rs). CPU7 publishes the value with a release store. The software-generated interrupt (SGI 14) tells CPU0 when to read that slot with an acquire load. The interrupt carries no payload.

Try the same example with two Cortex-A53 cores. Which value will CPU0 read now?

```sh
cargo xtask example --target a53 --example shared_memory
```

With two cores, CPU1 signals CPU0, so CPU0 reads `0x1001`.

## Explore the examples

The loader starts a kernel and a user-space root task on each core. Each example runs as the root task. Through [`moana_std`](moana_std/), it uses capabilities to control access to resources such as memory, threads and interrupts.

| Example | What to look for |
| --- | --- |
| [`ipi`](examples/qexample/src/bin/exceptions/ipi.rs) | Send an interrupt to one core or broadcast it to all cores. |
| [`sched_budget`](examples/qexample/src/bin/threads/sched_budget.rs) | Compare elapsed time and CPU time under round-robin, periodic and sporadic scheduling. |
| [`sched_donation`](examples/qexample/src/bin/threads/sched_donation.rs) | Watch a passive service borrow the caller's CPU budget and return it on reply. |
| [`fault_timeout`](examples/qexample/src/bin/exceptions/fault_timeout.rs) | Receive a fault on a dedicated endpoint when a worker exhausts its CPU budget. |
| [`fault_handler`](examples/qexample/src/bin/exceptions/fault_handler.rs) | Supervise a worker thread and distinguish fault messages from ordinary IPC. |

Use `--example` to select an example and `--target` to choose a QEMU configuration. Browse the [example sources](examples/qexample/src/bin/) by topic or list them from the repository root.

```sh
cargo xtask example --list
cargo xtask example --help
```

Running `cargo xtask example` without arguments boots [`hello`](examples/qexample/src/main.rs) on a single Cortex-A53 core. It prints `CPU0: Hello, Moana!` and shuts down QEMU.

If an example fails, [open an issue](https://github.com/hengtianzhang/moana/issues/new) with your host OS, QEMU version, command and first error.

## Moana on RK3399

The [OK3399-C board project](https://github.com/hengtianzhang/moana-ok3399-c) builds two kernel images for the RK3399. The loader places a copy of the appropriate image and a root task in each core's private RAM.

| CPU group | Kernel image | Running instances |
| --- | --- | --- |
| CPU0–CPU3 · Cortex-A53 | `kernel-a53` | 4 |
| CPU4–CPU5 · Cortex-A72 | `kernel-a72` | 2 |

### Six CPU workloads and GPU compute

The board serves a browser console over USB Ethernet. Watch the six cores run calculations, allocate pages, create thread control blocks and map memory while the Mali-T860 multiplies matrices. CPU0 also polls USB, so its usage stays high even when the workloads stop.

![Per-core activity and Mali-T860 matrix batches in the OK3399-C console](https://raw.githubusercontent.com/hengtianzhang/moana-ok3399-c/main/docs/console.gif)

### Recovering from a process fault

The calculator on CPU3 executes an illegal instruction. Its supervisor receives a fault message and rebuilds the process. Watch the restart count go from 0 to 1 while the calculator keeps PID 1.

![CPU3 calculator keeping PID 1 after the supervisor restarts it](https://raw.githubusercontent.com/hengtianzhang/moana-ok3399-c/main/docs/recovery.gif)

See two more board demos for [handwritten digit recognition](https://github.com/hengtianzhang/moana-ok3399-c#recognize-a-handwritten-digit) and [rendering a rotating cube](https://github.com/hengtianzhang/moana-ok3399-c#render-a-rotating-cube-on-the-mali-t860).

### Try it on hardware

The board workflow has only been tested on Apple Silicon macOS with an OK3399-C V1.1 and compatible boot firmware. [Check the hardware and tool requirements](https://github.com/hengtianzhang/moana-ok3399-c#before-you-start) before trying it.

[Generate the RK3399 reference project](tools/cargo-moana/README.md#target-an-rk3399-board) to inspect the CPU assignments in `xtask/src/targets.rs`. The OK3399-C project adds its own firmware, device configuration and applications. It also extends `cargo xtask` with commands to build firmware, run the board and check USB connectivity.

QEMU demonstrates functional behavior. Establishing timing bounds requires analysis of the target hardware, workload and contention for shared resources.

## Start a project

Use [`cargo-moana`](tools/cargo-moana/README.md) to create a standalone Rust workspace. Install it from crates.io with Rust nightly. If needed, run `rustup toolchain install nightly` first.

```sh
cargo +nightly install cargo-moana
```

| Goal | Create the workspace | Run inside the new directory |
| --- | --- | --- |
| Modify the eight-core example | `cargo moana new demo --example --target a76` | `cargo xtask run --example shared_memory` |
| Build your own application | `cargo moana new my-project` | `cargo xtask build` |

### Customize your project with `xtask`

`cargo moana new` creates the workspace. From then on, `cargo xtask` runs Rust code in that workspace. The commands belong to your project, so you can review and version them with the code they build.

For example, an application project starts with two binaries in `app.pkg`. To package a third, add its source under `user/apps/src/bin/` and include it in the package list in `xtask/src/main.rs`. You can also add a command to deploy the resulting loader to your board. See the [step-by-step guide](tools/cargo-moana/README.md#customize-the-build-with-xtask).

Run `cargo xtask --help` in the workspace you are using. This repository provides `example`, generated QEMU workspaces provide `run`, and generated application workspaces provide `build` and `verify`.

## Compatibility

While the architecture evolves, Moana prioritizes clear interfaces and a maintainable design.

- **Source API.** The documented public API of `moana_std` remains backward compatible throughout 1.x. Kernel and loader board configuration interfaces may change, requiring updates to board configurations.
- **User-space ABI.** The ABI may evolve. We aim to preserve field offsets, operation numbers, calling conventions and semantics. We weigh compatibility against runtime overhead and maintenance costs. Deploy user images with a kernel that supports their ABI.
- **Generated projects.** Upgrade the kernel, loader and build dependencies together, then repackage and redeploy. Keep board configurations and build scripts in version control. To adopt a newer template, generate a reference project for the same board and merge your customizations. The loader and kernel must agree on the boot handoff protocol, which can change between releases.

Once there are production deployments with existing applications, Moana will freeze the user-space ABI for production releases.

## Repository layout

| Path | Contents |
| --- | --- |
| [`moana/`](moana/) | Microkernel, including capabilities, scheduling, IPC and virtual memory |
| [`moana_ldr/`](moana_ldr/) | Boot loader for per-core kernels and root tasks |
| [`moana_std/`](moana_std/) | User-space runtime and system call interfaces |
| [`examples/`](examples/) | QEMU examples, console runtime and helpers |
| [`crates/`](crates/), [`macros/`](macros/) | Shared libraries and procedural macros |
| [`tools/`](tools/) | Build, linking, project generation and QEMU tools |

## Development

Run the full verification sequence from the repository root.

```sh
cargo xtask verify
```

Verification runs the following steps in order. All compilation and documentation builds use the Release profile.

| Command | Purpose |
| --- | --- |
| `cargo xtask fmt` | Format the workspace. |
| `cargo xtask build` | Build the host workspace and both AArch64 bare-metal targets. |
| `cargo xtask clippy` | Lint the host workspace and both bare-metal targets. |
| `cargo xtask test` | Run host tests. |
| `cargo xtask doc` | Generate documentation for the host and both bare-metal targets. |

The kernel and loader target `aarch64-unknown-none-softfloat`. User programs target `aarch64-unknown-none`. Add `--verbose` to see the full commands. See the [development guidelines](AGENTS.md).

## Publishing

From the repository root, package the publishable crates and verify Release builds from their archives.

```sh
cargo xtask publish --dry-run
```

Maintainers with crates.io credentials can publish with `cargo xtask publish --wait`. The command uploads crates in dependency order, skips versions already on crates.io and publishes `cargo-moana` last. It waits and retries after rate limits. Rerun the same command to resume an interrupted release.

## Contributing

What are you building with Moana? [Open an issue](https://github.com/hengtianzhang/moana/issues/new) to share your experience, discuss a design idea or report a bug. For bugs, include the steps to reproduce the problem and what you expected to happen.

We welcome documentation fixes, [QEMU examples](examples/qexample/src/bin/), tooling improvements and ARM64 board ports. If you’ve measured how workloads on one core affect another, we’d love to see your setup and results.

For code changes, run `cargo xtask verify` and summarize your tests in the pull request. For target-side changes, include the QEMU or board commands and results.

## License

Moana is licensed under the [Apache License 2.0](LICENSE).
