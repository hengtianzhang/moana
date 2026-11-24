//! 启动汇编完成初始化后进入的加载器主核代码。

use core::hint::spin_loop;

/// 加载器主核的 Rust 入口。
#[doc(hidden)]
#[unsafe(no_mangle)]
extern "Rust" fn primary() -> ! {
    loop {
        spin_loop();
    }
}
