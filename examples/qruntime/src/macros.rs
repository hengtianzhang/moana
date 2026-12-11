//! 提交格式化输出的宏。

/// 向 QEMU 串口提交格式化文本。
#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => {
        $crate::__write(::core::format_args!($($arg)*))
    };
}

/// 向 QEMU 串口提交一行格式化文本。
#[macro_export]
macro_rules! println {
    () => { $crate::print!("\r\n") };
    ($($arg:tt)*) => {
        $crate::print!("{}\r\n", ::core::format_args!($($arg)*))
    };
}
