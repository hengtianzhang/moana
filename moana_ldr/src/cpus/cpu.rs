//! Read the hardware affinity and logical CPU number of the current core.

use crate::config::{CpuMap, LoaderConfig};
use crate::cpus::CpuType;

pub(crate) const MPIDR_AFFINITY_MASK: u64 = 0x0000_00ff_00ff_ffff;

/// Each CPU calls this once after serial port initialization, prints core information as "this
/// core", and returns the logical core ID.
///
/// # Panics
///
/// This core affinity is not present in [`LoaderConfig::CPU_MAP`], or triggers when called on a
/// non-target platform.
pub(crate) fn cpus_init_cpu<C: LoaderConfig>() -> usize {
    let cpus = CpuMap::new::<C>();
    let aff = this_affinity();
    let cpuid = cpus
        .cpuid(aff)
        .unwrap_or_else(|| panic!("CPU affinity {aff:#010x} is missing from CPU_MAP"));
    println!("CPU{cpuid}: Booted on {aff:#010x}: {}", CpuType::read());
    cpuid
}

/// Read the `MPIDR_EL1` of the current core, preserving the original bit
/// positions of `Aff3` to `Aff0`.
///
/// # Panics
///
/// Triggered when calling with non-`AArch64` bare metal `softfloat` target.
pub(crate) fn this_affinity() -> u64 {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            let mpidr: u64;
            // SAFETY: The loader runs at EL1 and this instruction only reads the identifier
            // register of the current core.
            unsafe {
                core::arch::asm!(
                    "mrs {mpidr}, mpidr_el1",
                    mpidr = out(reg) mpidr,
                    options(nomem, nostack, preserves_flags),
                );
            }
            mpidr & MPIDR_AFFINITY_MASK
        },
        _ => unreachable!("MPIDR_EL1 requires an AArch64 bare-metal softfloat target"),
    }
}
