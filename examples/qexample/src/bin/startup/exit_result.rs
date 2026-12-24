//! Return `Result<(), ExitCode>` from `main`.
//!
//! CPU0 returns `Ok(())` for status 0. The other cores return `Err` for status 7.

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::ExitCode;

qsupport::exit_lifecycle!();

#[moana_std::main]
fn main() -> Result<(), ExitCode> {
    // On the same entry, different Result is returned across cores. Observe the
    // corresponding exit codes.
    let result = if qruntime::cpuid() == 0 { Err(ExitCode::from(7)) } else { Ok(()) };
    exit_lifecycle::returning(&format_args!("{result:?}"));
    result
}

#[moana_std::exit]
fn on_exit(code: i32) -> ! {
    exit_lifecycle::complete_exit(code)
}
