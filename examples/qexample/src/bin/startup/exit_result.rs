//! 展示 CPU0 返回 `Err` 时的退出码，以及其他核返回 `Ok` 时的退出码。

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::ExitCode;

qsupport::exit_lifecycle!();

#[moana_std::main]
fn main() -> Result<(), ExitCode> {
    exit_lifecycle::enter_main();
    if qruntime::cpuid() == 0 { Err(ExitCode::from(7)) } else { Ok(()) }
}

#[moana_std::exit]
fn on_exit(code: i32) -> ! {
    exit_lifecycle::complete_exit(code)
}
