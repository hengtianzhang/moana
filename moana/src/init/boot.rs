use core::marker::PhantomData;

use moa_boot::BootInfo;

use crate::config::KernelConfig;
use crate::global::KERNEL;
use crate::halt;

/// 本核的 Rust 启动入口，接收加载器通过 `x0` 传入的启动信息。
#[doc(hidden)]
#[moa_sec_macros::init]
pub(crate) extern "Rust" fn start_kernel<C: KernelConfig>(bootinfo: &BootInfo) -> ! {
    let _ = (PhantomData::<C>, bootinfo);

    // SAFETY: 本核只进入一次启动入口，异常已屏蔽，且全局状态尚未借用。
    let mut kernel = unsafe { KERNEL.fake_lock() };
    kernel.cpuid = bootinfo.cpuid;
    kernel.kernel_phys_base = bootinfo.kernel_phys_base;
    halt::halt()
}
