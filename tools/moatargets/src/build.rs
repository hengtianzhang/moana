//! Public build configuration and default settings for `AArch64`.

use crate::Capability;

/// Configure the action side.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scope {
    /// Kernel.
    Kernel,
    /// User space.
    User,
}

/// One side of the `Rust` target and required capability.
#[derive(Clone, Copy, Debug)]
pub struct RustTarget {
    /// Built-in target triplets for `Rust`.
    pub triple: &'static str,
    /// Required capability, cannot be disabled by the target.
    pub requires: &'static [Capability],
}

/// Cargo profile configuration.
#[derive(Clone, Copy, Debug)]
pub struct CargoProfile {
    /// Optimization level.
    pub opt_level: u8,
    /// Debug information level.
    pub debug: u8,
    /// Method for splitting debug information.
    pub split_debuginfo: &'static str,
    /// Symbol stripping method.
    pub strip: &'static str,
    /// Debug assertions.
    pub debug_assertions: bool,
    /// Overflow checking.
    pub overflow_checks: bool,
    /// The `panic` strategy.
    pub panic: &'static str,
    /// `LTO` mode.
    pub lto: &'static str,
    /// Incremental build.
    pub incremental: bool,
    /// Number of code generation units.
    pub codegen_units: u32,
    /// Path pruning range. The list requires the corresponding `nightly` feature.
    pub trim_paths: &'static str,
}

/// Shared build settings between kernel and user space. Instruction set strategy derived based on
/// capability assumptions of each side.
#[derive(Clone, Copy, Debug)]
pub struct BuildConfig {
    /// Architecture name.
    pub arch: &'static str,
    /// Kernel objective.
    pub kernel: RustTarget,
    /// User goal.
    pub user: RustTarget,
    /// Cargo Release profile.
    pub release: CargoProfile,
    /// Common `rustc` arguments on both sides, excluding CPU instruction extensions.
    pub rustc_args: &'static [&'static str],
    /// Linker arguments for the final ELF. The caller converts each one to `-Clink-arg=<argument>`.
    pub linker_args: &'static [&'static str],
}

/// Shared build configuration for the `AArch64` target.
pub const AARCH64: BuildConfig = BuildConfig {
    arch: "aarch64",
    kernel: RustTarget {
        triple: "aarch64-unknown-none-softfloat",
        requires: &[Capability::CacheGeometry],
    },
    user: RustTarget {
        triple: "aarch64-unknown-none",
        requires: &[Capability::Fp, Capability::Asimd],
    },
    release: CargoProfile {
        opt_level: 3,
        debug: 2,
        split_debuginfo: "off",
        strip: "none",
        debug_assertions: false,
        overflow_checks: false,
        panic: "abort",
        lto: "thin",
        incremental: false,
        codegen_units: 1,
        trim_paths: "all",
    },
    rustc_args: &[
        "-Ccode-model=small",
        "-Crelocation-model=static",
        "-Zfunction-sections=yes",
        "-Cforce-frame-pointers=no",
        "-Cforce-unwind-tables=no",
        "-Zstack-protector=none",
    ],
    linker_args: &["--no-undefined", "--gc-sections", "-z", "noexecstack"],
};
