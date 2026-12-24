//! Formatting macros for console output.

/// Submit formatted text to QEMU's serial port.
#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => {
        $crate::__write(::core::format_args!($($arg)*))
    };
}

/// Submit a formatted text line to QEMU's serial port.
#[macro_export]
macro_rules! println {
    () => { $crate::print!("\r\n") };
    ($($arg:tt)*) => {
        $crate::print!("{}\r\n", ::core::format_args!($($arg)*))
    };
}
