//! Trace startup and shutdown when `main` returns an `ExitCode`.
//!
//! The UART log shows the constructor, `main`, destructor and exit callback in order. Only the exit
//! callback receives the status code 42.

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
