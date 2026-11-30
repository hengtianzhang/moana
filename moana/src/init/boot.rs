use core::marker::PhantomData;

use moa_boot::BootInfo;

use crate::config::KernelConfig;
use crate::halt;

/// 本核的 Rust 启动入口，接收加载器通过 `x0` 传入的启动信息。
#[doc(hidden)]
#[moa_sec_macros::init]
pub(crate) extern "Rust" fn start_kernel<C: KernelConfig>(bi: &BootInfo) -> ! {
    let _ = (PhantomData::<C>, bi);
    halt::halt()
}
