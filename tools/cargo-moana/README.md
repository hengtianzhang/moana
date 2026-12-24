# cargo-moana

Create standalone Moana projects and runnable QEMU examples with Cargo.

## Install

Install `cargo-moana` from crates.io using Rust nightly. If you do not have nightly yet, run
`rustup toolchain install nightly` first.

```sh
cargo +nightly install cargo-moana
cargo moana new --help
```

## Create an application project

```sh
cargo moana new my-project
cd my-project
cargo xtask build
```

Choose the deployment target when you create the project. The generated workspace contains
`kernel/`, `loader/`, `user/root/`, `user/apps/` and `xtask/`. Start with the root task and application
entry points. The project README lists the output paths and explains the boot sequence.

## Create an example project

Install QEMU 10.2 or later and make sure `qemu-system-aarch64` is on your `PATH`.

```sh
cargo moana new demo --example
cd demo
cargo xtask run --list
cargo xtask run
```

The project includes the QEMU examples, their shared runtime and the QEMU configurations that
can be built at project creation time. The default example is `hello`. To change the example or
target for a single run, pass `--example` or `--target` to `cargo xtask run`.

## Options

`cargo moana new <PATH>` accepts a new path or an empty directory.

| Option | Effect |
| --- | --- |
| `-e`, `--example` | Generate a QEMU example project. The default is an application project. |
| `-t <TARGET>`, `--target <TARGET>` | Set the deployment board or default QEMU target. Defaults to `a53-up`. |
| `-L <PATH>`, `--local <PATH>` | Use a local Moana checkout for dependencies. The default source is crates.io. |
| `-n`, `--no-git` | Skip Git initialization. By default the generator creates a repository on branch `main`. |

QEMU targets accept short and full names. Both project types include `rust-toolchain.toml` and
`rustfmt.toml`. Application projects also include `clippy.toml`. The generator runs `cargo fmt` in
the new project's root directory and reports an error if formatting fails.
