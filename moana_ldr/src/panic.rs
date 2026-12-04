//! 加载器的 Rust panic 处理。

use core::panic::PanicInfo;

use crate::arch::{__boot_panic, disable_exceptions};
use crate::config::LoaderConfig;
use crate::print::{PRINT_LOCK, print_unlocked};

/// 输出当前板型的 panic 信息，随后停机。
/// 获取控制台锁后持锁到停机。持锁的核进入 panic 时会在取锁处自旋。
///
/// # Safety
/// `C` 须为此加载器镜像的板型，串口须已初始化并保持 Device 映射有效。
#[doc(hidden)]
#[cold]
pub unsafe fn __panic<C: LoaderConfig>(info: &PanicInfo<'_>) -> ! {
    disable_exceptions();
    let _guard = PRINT_LOCK.lock();
    // SAFETY: 调用方保证板型和串口有效，当前核持有控制台锁。
    unsafe {
        print_unlocked::<C>(&format_args!(
            "\n========== MOANA LOADER PANIC ==========\n\
             {info}\n\
             ========================================\n"
        ));
    }
    // SAFETY: 裸机目标在 EL1 调用，停等入口会屏蔽异常。
    unsafe { __boot_panic() }
}
