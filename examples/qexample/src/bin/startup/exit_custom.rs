//! Implement `Termination` for a custom result type.
//!
//! Returning `Status(9)` from `main` passes 9 to the exit callback.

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
