//! 通过板级早期串口输出格式化文本。

use core::fmt::{self, Write};

use crate::{EarlySerial, LdrConfig, Spinlock};

unsafe extern "Rust" {
    /// 由 `runtime_ldr` 生成的板级打印入口。
    ///
    /// # Safety
    /// 串口须已初始化并保持 Device 映射有效，后续访问须经控制台锁串行化。
    #[doc(hidden)]
    pub fn __print(args: fmt::Arguments<'_>);
}

struct SerialWriter<'a, S> {
    serial: &'a S,
}

impl<S: EarlySerial> Write for SerialWriter<'_, S> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        // SAFETY: SerialWriter 只在已初始化且持有控制台锁的 __print_for 中使用。
        unsafe { self.serial.write_bytes(text.as_bytes()) };
        Ok(())
    }
}

static PRINT_LOCK: Spinlock<()> = Spinlock::new(());

/// 通过板型 `C` 的早期串口输出格式化参数。
///
/// # Safety
/// `C` 须为此镜像的板型。串口须已初始化并保持 Device 映射有效，
/// 后续访问须经同一控制台锁串行化。
#[doc(hidden)]
pub unsafe fn __print_for<C: LdrConfig>(args: fmt::Arguments<'_>) {
    let _guard = PRINT_LOCK.lock();
    let _ = SerialWriter { serial: C::SERIAL }.write_fmt(args);
}

/// 向板级早期串口输出格式化文本。
/// 控制台锁被占用时自旋等待。
///
/// # Safety
/// 须在使用 `runtime_ldr` 的加载器镜像中从 `unsafe` 上下文调用。
/// 串口须已初始化并保持 Device 映射有效，后续访问须经控制台锁串行化。
#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => {
        $crate::__print(::core::format_args!($($arg)*))
    };
}

/// 向板级早期串口输出格式化文本，并追加换行。
///
/// # Safety
/// 安全要求同 [`print!`](macro@crate::print)。
#[macro_export]
macro_rules! println {
    () => {
        $crate::print!("\n")
    };
    ($($arg:tt)*) => {
        $crate::print!("{}\n", ::core::format_args!($($arg)*))
    };
}
