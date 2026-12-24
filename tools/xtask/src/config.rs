//! Build matrix settings for cross-compilation targets and host-only directories.

use moatargets::AARCH64;

/// Derive the kernel (softfloat, including the loader) and user targets from the architecture
/// definitions in moatargets.
///
/// Build every crate outside [`HOST_ONLY_DIRS`] for each target. Each crate's target conditions
/// exclude unrelated code, so the build also checks those boundaries.
pub(crate) const CROSS_TARGETS: &[&str] = &[AARCH64.kernel.triple, AARCH64.user.triple];

/// Exclude host-only directories containing procedural macros and tools from cross-compilation.
pub(crate) const HOST_ONLY_DIRS: &[&str] = &["macros", "tools"];
