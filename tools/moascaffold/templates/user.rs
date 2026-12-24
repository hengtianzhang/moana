//! User program entry point.

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::moa::barrier::cpu_relax;

#[moana_std::main]
fn main() -> ! {
    loop {
        cpu_relax();
    }
}
