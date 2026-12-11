//! 展示如何用 `Termination` 将应用返回值转换为退出码。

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
    exit_lifecycle::enter_main();
    Status(9)
}

#[moana_std::exit]
fn on_exit(code: i32) -> ! {
    exit_lifecycle::complete_exit(code)
}
