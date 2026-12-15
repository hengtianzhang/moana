//! 演示 `main` 返回 `()` 时的默认退出状态。
//!
//! 根任务先执行析构，随后退出回调收到 0。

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
