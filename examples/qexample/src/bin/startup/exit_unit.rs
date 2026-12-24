//! Check the exit status when `main` returns `()`.
//!
//! The destructor runs before the exit callback receives status 0.

#![no_std]
#![cfg_attr(not(test), no_main)]

qsupport::exit_lifecycle!();

#[moana_std::main]
fn main() {
    exit_lifecycle::returning(&format_args!("()"));
}

#[moana_std::exit]
fn on_exit(code: i32) -> ! {
    exit_lifecycle::complete_exit(code)
}
