//! 演示从 `main` 返回 `ExitCode`。
//!
//! 串口依次出现构造、入口、析构和退出回调，回调收到 42。

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::ExitCode;

qsupport::exit_lifecycle!();

#[moana_std::main]
fn main() -> ExitCode {
    exit_lifecycle::returning(&format_args!("ExitCode(42)"));
    ExitCode::from(42)
}

#[moana_std::exit]
fn on_exit(code: i32) -> ! {
    exit_lifecycle::complete_exit(code)
}
