//! Panic 属性宏的公开签名和调用方名称隔离。

use core::panic::PanicInfo as Info;

// 调用方同名类型和常量不应影响宏生成的类型路径及参数绑定。
struct PanicInfo;

use PanicInfo as info;

#[moa_rt_std_macros::panic]
fn on_panic(_details: &Info<'_>) -> ! {
    panic!("custom panic callback")
}

#[test]
fn handler_preserves_its_rust_signature_and_caller_names() {
    let _: fn(&Info<'_>) -> ! = on_panic;
    let _: PanicInfo = info;
}
