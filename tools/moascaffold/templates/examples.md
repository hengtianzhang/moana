# Moana QEMU examples

Each example runs as a Moana root task in QEMU. Install rustup and QEMU 10.2 or later and make
sure `qemu-system-aarch64` is on your `PATH`. The project [pins the Rust toolchain](rust-toolchain.toml).

## Run an example

```sh
cargo xtask run
cargo xtask run --list
cargo xtask run --help
```

The default example, `hello`, prints `Hello, Moana!` on the serial console from each core and
shuts down the virtual machine. Use `-l` (`--list`) to list names and descriptions by category.
Select an example with `-e` (`--example <NAME>`).

## Select a QEMU target

The default target is the one chosen at project creation. Use `-t` (`--target <TARGET>`) with a
short or full name to switch to another target in the project. See `xtask/targets.json` for the
available configurations. Check each example's requirements for core count and CPU capabilities.

## Find the source

| Path | Contents |
| --- | --- |
| `user/src/main.rs` | Entry point for `hello` |
| `user/src/bin/` | Other examples grouped by topic |
| `user/Cargo.toml` | Mapping from example names to entry points |
| `crates/qruntime/`, `crates/qsupport/` | Shared console runtime and setup helpers |
| `kernel/src/bin/`, `loader/src/bin/` | Kernel and loader entry points for each QEMU target |
| `xtask/targets.json` | Default target, compiler options and QEMU arguments |

## Build artifacts and logs

`run` builds the selected example and kernel in Release mode, embeds the boot package in the
loader and starts QEMU with the resulting ELF.

With Cargo's default target directory, the boot package, ELF files and logs live under
`target/moana/<target>/<example>/`. The `build/` subdirectory holds the ELF files and `logs/` holds
the logs. Runs share the Cargo build cache at `target/moana/build-cache/`.

Pass `-v` or `--verbose` for the full build output and the exact QEMU command.
