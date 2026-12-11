//! 展示返回 `ExitCode` 后，退出回调收到的状态。

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::ExitCode;

qsupport::exit_lifecycle!();

#[moana_std::main]
fn main() -> ExitCode {
    exit_lifecycle::enter_main();
    ExitCode::from(42)
}

#[moana_std::exit]
fn on_exit(code: i32) -> ! {
    exit_lifecycle::complete_exit(code)
}
