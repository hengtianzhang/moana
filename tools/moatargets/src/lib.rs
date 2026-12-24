//! Board configurations, CPU capabilities and build plans.
//!
//! [`TargetId`] selects a [`TargetSpec`] from the catalog. The spec describes the platform and its
//! core groups. The `moaqemu` crate supplies QEMU runtime arguments.
//!
//! # Heterogeneous systems
//!
//! [`TargetSpec::cpus`] maps each logical CPU to its MPIDR affinity and [`CoreGroup`]. Cores in a
//! group share a kernel image. Each core runs its own instance. Use [`BuildPlan::core_groups`] for
//! per-group builds or [`BuildPlan::shared_user_plan`] to compile one user
//! image for multiple groups.
//!
//! # Configuration and validation
//!
//! Each group combines the requirements of both [`RustTarget::requires`] sets with the platform's
//! [`TargetSpec::enable`] and the group's [`CoreGroup::enable`]. Select features, errata and
//! mitigations explicitly. [`TargetSpec::validate`] checks the structure and reports missing
//! dependencies without adding them.
//!
//! [`TargetSpec::build_plan`] also rejects conflicts and unimplemented features. A build requires
//! standard descriptors, 4 KiB pages and 48-bit virtual addresses. Regenerate the project after
//! changing target parameters.
//!
//! [`CorePlan::constants`] generates the kernel's [`moa_boot::BootConfig`] for each group.
//! [`LoaderPlan::constants`] generates the loader configuration for the groups that run it.
//! [`CorePlan::rustflags`] supplies the compiler flags.
//!
//! # Target ABI and code generation
//!
//! [`AARCH64`] defines two bare-metal targets. Host tools use the host ABI.
//!
//! - `aarch64-unknown-none` defaults to `+v8a,+strict-align,+neon`. User code passes arguments in
//!   FP/SIMD registers. Disabling NEON cannot change the calling convention.
//! - `aarch64-unknown-none-softfloat` defaults to `+v8a,+strict-align,-neon`. The kernel checks
//!   FP/SIMD support, grants user access and preserves thread state. Keep user flags such as
//!   `+neon`, `+aes` and `+sve` out of ordinary kernel builds.
//!
//! `v8a` selects baseline Armv8-A. `strict-align` constrains compiler-generated accesses. Page
//! attributes, MMIO widths and the `SCTLR_EL1` alignment policy still apply independently.
//!
//! CRC and LSE use general-purpose registers and can work with soft-float after hardware checks.
//! The user target leaves CRC, LSE, AES, FP16, SVE and SME disabled by default. Support for 128-bit
//! atomics alone cannot establish LSE or LSE128 support because a baseline implementation can use
//! exclusive accesses.
//!
//! [`CodegenDef::scopes`] and [`CodegenDef::requires`] determine flags for each group. All
//! prerequisites for a flag must hold in the same group. For example, `+aes` requires both AES and
//! PMULL. [`CodegenDef::requires_if`] covers additional requirements of flag combinations.
//!
//! For the loader, intersect the capabilities of all groups that run it and take the union of their
//! errata and mitigations. Check implicit LLVM extensions, function-level `target_feature`,
//! assembly and precompiled code. Reject conflicts with mandatory
//! [`Implementation::target_features`] and [`Implementation::linker_fixes`] regardless
//! of argument order.
//!
//! # Boot
//!
//! Startup assembly relies on the target configuration until Rust initialization can check the
//! hardware. Every core in a group must support at least the configured ASID width.
//!
//! # DMA alignment
//!
//! Set [`TargetParameters::dma_cache_alignment_bytes`] to `None` if DMA needs no extra isolation.
//! This produces `DMA_CACHE_ALIGNMENT = 0`. Otherwise use `Some(n)` with a power of two from 4 to
//! 4096 bytes. The build rejects values larger than the base page.
//!
//! Check the granule on every core and account for cache lines, writeback granules and errata along
//! the entire device path. CPU registers alone cannot establish the platform requirement. The
//! kernel passes the checked value to the root task in `RootBootInfo::dma_cache_alignment`.
//!
//! # References for catalog maintenance
//!
//! Use [Linux v7.0](https://github.com/torvalds/linux/tree/v7.0) to check coverage and correctness.
//! Moana defines its own policies. The following paths are relative to that Linux source tree.
//!
//! - Check register encodings in `arch/arm64/tools/sysreg` and user-visible semantics in
//!   `arch/arm64/include/uapi/asm/hwcap.h` and `Documentation/arch/arm64/elf_hwcaps.rst`. Check
//!   detection, revision-specific exceptions, and configuration in
//!   `arch/arm64/kernel/cpufeature.c`, `cpu_errata.c`, and `arch/arm64/Kconfig`.
//! - The files `sve.rst`, `sme.rst`, `pointer-authentication.rst`, `memory-tagging-extension.rst`,
//!   and `gcs.rst` in `Documentation/arch/arm64/` document state and user conventions;
//!   `arch/arm64/kernel/fpsimd.c` and `arch/arm64/include/asm/fpsimd.h` handle state management,
//!   while `arch/arm64/include/uapi/asm/sve_context.h` and `sigcontext.h` define register layout
//!   and `ZA_SIG_REGS_SIZE`.
//!   The `__SVE_VQ_MAX` in the signal ABI is reserved for future extension and should not be
//!   considered the current hardware length limit.
//! - `Documentation/arch/arm64/silicon-errata.rst`, `arch/arm64/kernel/cpu_errata.c`,
//!   `entry-common.c`, `traps.c` verify CPU matching, exception handling, and RAS workarounds;
//!   `drivers/clocksource/arm_arch_timer.c`, `drivers/irqchip/irq-gic-v3.c`, `irq-gic-v3-its.c`
//!   verify timer and GIC/ITS functionality; `drivers/iommu/arm/` under `arm-smmu/arm-smmu-impl.c`,
//!   `arm-smmu-v3/arm-smmu-v3.c`, and `drivers/perf/arm_smmuv3_pmu.c` verify SMMU, PMCG counter,
//!   and disable constraints.
//! - Check Spectre mitigations and firmware interfaces in `arch/arm64/kernel/proton-pack.c`,
//!   `entry.S`, and `entry-common.c`. Check BHB, barriers, and address space switches in
//!   `arch/arm64/include/asm/assembler.h`, `barrier.h`, and `arch/arm64/mm/context.c`. Check CPU
//!   identity, cache granularity, and non-coherent DMA in `arch/arm64/include/asm/cputype.h`,
//!   `cache.h`, and `arch/arm64/mm/dma-mapping.c`.
//! - Verify counter frequency property in
//!   `Documentation/devicetree/bindings/timer/arm,arch_timer.yaml`. Verify PSCI channel and version
//!   semantics in `Documentation/devicetree/bindings/arm/psci.yaml` and
//!   `drivers/firmware/psci/psci.c`.
//!
//! In [LLVM llvmorg-22.1.4](https://github.com/llvm/llvm-project/tree/llvmorg-22.1.4), check
//! dependencies such as SVE on `FullFP16` and SVESHA3 on SHA3 in
//! `llvm/lib/Target/AArch64/AArch64Features.td`. Check how SVE combines with I8MM and BF16 in
//! `AArch64SVEInstrInfo.td`. Check SLS instruction coverage, thunks, and barrier generation in
//! `AArch64SLSHardening.cpp`.
//! The upstream source code does not necessarily include all rustc patches. Final hardware
//! semantics must still be verified against Arm DDI 0487 and chip manuals.

mod build;
mod capabilities;
mod catalog;
mod codegen;
mod parameters;
mod plan;
mod target;
mod targets;
mod validation;
pub use build::{AARCH64, BuildConfig, CargoProfile, RustTarget, Scope};
pub use capabilities::{CapabilityDef, Implementation, Status, capability_definition};
pub use codegen::{Codegen, CodegenDef, ConditionalRequirement};
pub use moa_cpucap::Capability;
pub use parameters::{
    CoreParameters, Parameter, ParameterRule, ParameterValue, TargetParameters, TranslationMode,
};
pub use plan::{BuildPlan, ConstItem, ConstValue, CorePlan, LoaderPlan, SharedUserPlan};
pub use target::{CoreGroup, Cpu, CpuModel, TargetId, TargetSpec};
pub use validation::ConfigError;
