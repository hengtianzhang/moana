//! 通过板级早期串口输出格式化文本。

use core::fmt::{self, Write};
use core::marker::PhantomData;

use crate::config::LoaderConfig;
use crate::drivers::serial;
use crate::sync::Spinlock;

unsafe extern "Rust" {
    /// 由 `runtime_ldr` 生成的板级打印入口。
    ///
    /// # Safety
    /// 须在主核完成串口初始化后调用，且串口的 Device 映射须保持有效。
    #[doc(hidden)]
    pub fn __print(args: &fmt::Arguments<'_>);
}

struct SerialWriter<C>(PhantomData<C>);

impl<C: LoaderConfig> Write for SerialWriter<C> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        // SAFETY: SerialWriter 只在串口已初始化且持有控制台锁时使用。
        unsafe { serial::write_bytes::<C>(text.as_bytes()) };
        Ok(())
    }
}

pub(crate) static PRINT_LOCK: Spinlock<()> = Spinlock::new(());

/// 通过板型 `C` 的早期串口输出格式化参数。
///
/// # Safety
/// `C` 须为此镜像的板型。串口须已初始化并保持 Device 映射有效，
/// 后续访问须经同一控制台锁串行化。
#[doc(hidden)]
pub unsafe fn __print_for<C: LoaderConfig>(args: &fmt::Arguments<'_>) {
    let _guard = PRINT_LOCK.lock();
    // SAFETY: 调用方保证串口就绪，当前核持有控制台锁。
    unsafe { print_unlocked::<C>(args) };
}

/// 在已持有控制台锁时输出格式化参数。
///
/// # Safety
/// `C` 须为此镜像的板型，串口须已初始化并保持 Device 映射有效。
/// 调用期间须持有 [`PRINT_LOCK`]。
pub(crate) unsafe fn print_unlocked<C: LoaderConfig>(args: &fmt::Arguments<'_>) {
    let _ = SerialWriter::<C>(PhantomData).write_fmt(*args);
}

/// 向板级早期串口输出格式化文本。
/// 在 `runtime_ldr` 生成的加载器镜像中，主核完成串口初始化后即可调用。
/// 控制台锁被占用时自旋等待。
#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => {{
        let args = ::core::format_args!($($arg)*);
        // SAFETY: 启动主核先初始化串口，之后才执行打印。
        unsafe { $crate::__print(&args) }
    }};
}

/// 向板级早期串口输出格式化文本，并追加换行。
/// 输出行为同 [`print!`](macro@crate::print)。
#[macro_export]
#[allow_internal_unstable(format_args_nl)]
macro_rules! println {
    () => {
        $crate::print!("\n")
    };
    ($($arg:tt)*) => {{
        let args = ::core::format_args_nl!($($arg)*);
        // SAFETY: 启动主核先初始化串口，之后才执行打印。
        unsafe { $crate::__print(&args) }
    }};
}
