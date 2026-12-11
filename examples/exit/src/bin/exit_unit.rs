//! 展示不写返回类型时，退出回调收到 0。

#![no_std]
#![cfg_attr(not(test), no_main)]

#[moana_std::main]
fn main() {
    exit::enter_main();
}

#[moana_std::exit]
fn on_exit(code: i32) -> ! {
    exit::complete_exit(code)
}
