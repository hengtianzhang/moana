//! 启动后进入根任务；在这里添加应用逻辑。

#![no_std]
#![cfg_attr(not(test), no_main)]

#[moana_std::main]
fn main() -> ! {
    loop {
        core::hint::spin_loop();
    }
}
