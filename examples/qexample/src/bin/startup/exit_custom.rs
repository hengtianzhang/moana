//! 演示为应用类型实现 `Termination`，把返回值转换为退出码。
//!
//! 返回 `Status(9)` 后，退出回调收到 9。

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::{ExitCode, Termination};

qsupport::exit_lifecycle!();

struct Status(u8);

impl Termination for Status {
    fn report(self) -> ExitCode {
        ExitCode::from(i32::from(self.0))
    }
}

#[moana_std::main]
fn main() -> Status {
    exit_lifecycle::returning(&format_args!("Status(9), converted by Termination::report"));
    Status(9)
}

#[moana_std::exit]
fn on_exit(code: i32) -> ! {
    exit_lifecycle::complete_exit(code)
}
