//! 加载器的 Rust panic 处理。

use core::panic::PanicInfo;

use crate::LdrConfig;
use crate::head::__boot_panic;
use crate::print::__print_for;

/// 输出当前板型的 panic 信息，随后停机。
/// 持有控制台锁的核进入 panic 时，会在打印处自旋。
///
/// # Safety
/// `C` 须为此加载器镜像的板型，串口须已初始化并保持 Device 映射有效。
#[doc(hidden)]
#[cold]
pub unsafe fn __panic<C: LdrConfig>(info: &PanicInfo<'_>) -> ! {
    // SAFETY: 调用方保证板型、串口初始化及映射，打印入口取得控制台锁。
    unsafe { __print_for::<C>(format_args!("{info}\n")) };
    // SAFETY: 裸机目标在 EL1 调用，停等入口会屏蔽异常。
    unsafe { __boot_panic() }
}
