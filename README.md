# Moana

**English** · [简体中文](README.zh-CN.md)

Moana is a Rust microkernel for AArch64, designed for embedded systems with hard real-time requirements.

**Each core runs its own kernel instance.** It schedules local threads and manages its own kernel objects and address spaces. Tasks on different cores exchange data through shared memory and signal each other with interprocessor interrupts.

[Run in QEMU](#run-in-qemu) · [Explore the examples](#explore-the-examples) · [Start a project](#start-a-project) · [Compatibility](#compatibility)

## Run in QEMU

Boot eight Cortex-A76 cores and watch CPU7 send a value to CPU0. You need Git, rustup and QEMU 10.2 or later, with `qemu-system-aarch64` on your `PATH`. The repository [pins the Rust toolchain and bare-metal targets](rust-toolchain.toml).

```sh
git clone https://github.com/hengtianzhang/moana.git
cd moana
cargo xtask example --target a76 --example shared_memory
```

Each core writes `0x1000 + cpu_id` to its own slot in shared RAM, then signals the next core. Look for these two lines in the console output. Other cores may print between them.

```text
CPU7: Wrote 0x1007 to shared RAM; notify CPU0 with SGI 14
CPU0: Received the interrupt and read CPU7's value 0x1007 from RAM
```

The interrupt (SGI 14) tells CPU0 when to read. The value itself stays in shared RAM. [Follow the exchange in Rust](examples/qexample/src/bin/memory/shared_memory.rs).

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
| [`sched_budget`](examples/qexample/src/bin/threads/sched_budget.rs) | Compare elapsed time and CPU time under three scheduling policies. |
| [`fault_handler`](examples/qexample/src/bin/exceptions/fault_handler.rs) | Supervise a worker thread and distinguish fault messages from ordinary IPC. |

Use `--example` to select an example and `--target` to choose a QEMU configuration. Browse the [example sources](examples/qexample/src/bin/) by topic or list them from the repository root.

```sh
cargo xtask example --list
cargo xtask example --help
```

Running `cargo xtask example` without arguments boots [`hello`](examples/qexample/src/main.rs) on a single Cortex-A53 core. It prints `CPU0: Hello, Moana!` and shuts down QEMU.

If an example fails, [open an issue](https://github.com/hengtianzhang/moana/issues/new) with your host OS, QEMU version, command and first error.

## Moana on RK3399

A separate RK3399 project runs Moana on all six cores of the OK3399-C board, with four Cortex-A53 cores and two Cortex-A72 cores. Its board configuration, firmware and applications live outside this repository.

The QEMU examples demonstrate functionality. Timing guarantees require analysis of the target hardware and workload.

## Start a project

Install [`cargo-moana`](tools/cargo-moana/README.md) from crates.io using Rust nightly. If needed, install nightly first with `rustup toolchain install nightly`.

```sh
cargo +nightly install cargo-moana
```

### Application project

```sh
cargo moana new my-project
cd my-project
cargo xtask build
```

The project includes a loader, a kernel, a root task and two application entry points. The build produces a loader ELF with the kernel and application packages embedded. The generated README describes the output paths and boot sequence.

### Example project

```sh
cargo moana new moana-demo --example
cd moana-demo
cargo xtask run --list
cargo xtask run
```

This project includes the QEMU examples and their shared runtime. By default, `run` starts `hello` on the target chosen at project creation. Override it with `--target` or select another example with `--example`. To use a local Moana checkout, pass `--local <PATH>` to `cargo moana new`.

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

The kernel and loader target `aarch64-unknown-none-softfloat`. User programs target `aarch64-unknown-none`. Add `--verbose` to see the full commands. See the [development guidelines (Chinese)](AGENTS.md).

## Publishing

From the repository root, package the publishable crates and verify Release builds from their archives.

```sh
cargo xtask publish --dry-run
```

Maintainers with crates.io credentials can publish with `cargo xtask publish --wait`. The command uploads crates in dependency order, skips versions already on crates.io and publishes `cargo-moana` last. It waits and retries after rate limits. Rerun the same command to resume an interrupted release.

## License

Moana is licensed under the [Apache License 2.0](LICENSE).
