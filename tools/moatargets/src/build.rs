//! `AArch64` 的公共构建类型和默认设置。

use crate::Capability;

/// 配置作用侧。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scope {
    /// 内核。
    Kernel,
    /// 用户态。
    User,
}

/// 一侧的 `Rust` 目标及必选能力。
#[derive(Clone, Copy, Debug)]
pub struct RustTarget {
    /// `Rust` 内置目标三元组。
    pub triple: &'static str,
    /// 必选能力，不能被目标禁用。
    pub requires: &'static [Capability],
}

/// `Cargo` `profile` 配置。
#[derive(Clone, Copy, Debug)]
pub struct CargoProfile {
    /// 优化等级。
    pub opt_level: u8,
    /// 调试信息等级。
    pub debug: u8,
    /// 调试信息拆分方式。
    pub split_debuginfo: &'static str,
    /// 符号剥离方式。
    pub strip: &'static str,
    /// 调试断言。
    pub debug_assertions: bool,
    /// 溢出检查。
    pub overflow_checks: bool,
    /// `panic` 策略。
    pub panic: &'static str,
    /// `LTO` 模式。
    pub lto: &'static str,
    /// 增量构建。
    pub incremental: bool,
    /// 代码生成单元数。
    pub codegen_units: u32,
    /// 路径裁剪范围；清单需要相应 `nightly` 功能。
    pub trim_paths: &'static str,
}

/// 内核与用户态共用的构建设置；指令集策略按作用侧另选。
#[derive(Clone, Copy, Debug)]
pub struct BuildConfig {
    /// 架构名。
    pub arch: &'static str,
    /// 内核目标。
    pub kernel: RustTarget,
    /// 用户目标。
    pub user: RustTarget,
    /// `Cargo` `release` `profile`。
    pub release: CargoProfile,
    /// 两侧共同的 `rustc` 参数，不包含 `CPU` 指令扩展。
    pub rustc_args: &'static [&'static str],
    /// 最终 `ELF` 的链接参数，调用方逐项转换为 -`Clink`-`arg`。
    pub linker_args: &'static [&'static str],
}

/// `AArch64` 公共设置；所有目标复用同一份定义。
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
