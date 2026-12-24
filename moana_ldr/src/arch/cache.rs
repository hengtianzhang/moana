//! Cache maintenance for the loader.

use moa_uapi::PhysRange;

use crate::config::LoaderConfig;

/// Evict newly written executable memory to a consistent point for
/// out-of-order fetch by other cores.
pub(crate) fn clean_kernel_code<C: LoaderConfig>(range: &PhysRange) {
    clean_to_poc::<C>(range);
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: Wait for cache cleanup in the same shareability domain to complete.
            unsafe { core::arch::asm!("dsb ish", options(nostack, preserves_flags)) };
        },
        _ => unreachable!(),
    }
}

/// Write back the hardware table initialized by the loader to a consistent point.
pub(crate) fn clean_device_tables<C: LoaderConfig>(range: &PhysRange) {
    clean_to_poc::<C>(range);
    moa_barrier::system_complete();
}

fn clean_to_poc<C: LoaderConfig>(range: &PhysRange) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::arch::asm;

            use moa_align::align_down;

            let step = u64::from(C::DCACHE_MAINTENANCE_STEP_BYTES);
            let mut line = align_down(range.start.value(), step);
            while line < range.end.value() {
                // SAFETY: The caller provides a regular memory range with an identity mapping.
                unsafe {
                    asm!("dc cvac, {line}", line = in(reg) line, options(nostack, preserves_flags));
                };
                line += step;
            }
        },
        _ => {
            let _ = (range, C::DCACHE_MAINTENANCE_STEP_BYTES);
            unreachable!("cache cleaning requires an AArch64 bare-metal softfloat target")
        },
    }
}
