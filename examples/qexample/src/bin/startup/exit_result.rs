//! 演示从 `main` 返回 `Result<(), ExitCode>`。
//!
//! CPU0 用 `Err` 指定退出码 7，其余核用 `Ok(())` 返回 0。

#![no_std]
#![cfg_attr(not(test), no_main)]

use moana_std::ExitCode;

qsupport::exit_lifecycle!();

#[moana_std::main]
fn main() -> Result<(), ExitCode> {
    // 同一个入口在各核返回不同的 Result，观察对应的退出码。
    let result = if qruntime::cpuid() == 0 { Err(ExitCode::from(7)) } else { Ok(()) };
    exit_lifecycle::returning(&format_args!("{result:?}"));
    result
}

#[moana_std::exit]
fn on_exit(code: i32) -> ! {
    exit_lifecycle::complete_exit(code)
}
