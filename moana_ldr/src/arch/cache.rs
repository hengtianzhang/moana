//! 加载器的缓存维护。

use moa_uapi::PhysRange;

use crate::config::LoaderConfig;

/// 将新写入的可执行内存清理到一致点，供其他核取指。
pub(crate) fn clean_kernel_code<C: LoaderConfig>(range: &PhysRange) {
    clean_to_poc::<C>(range);
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: 等待缓存清理在内共享域完成。
            unsafe { core::arch::asm!("dsb ish", options(nostack, preserves_flags)) };
        },
        _ => unreachable!(),
    }
}

/// 将加载器初始化的硬件表写回一致点。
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
                // SAFETY: 调用方提供恒等映射的普通内存范围。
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
