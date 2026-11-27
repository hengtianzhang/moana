//! 退出宏在宿主保留回调和签名的公开接口测试。

#[moa_rt_std_macros::exit]
fn on_exit(code: i32) -> ! {
    panic!("exit code {code}")
}

#[test]
#[should_panic(expected = "exit code -7")]
fn exit_handler_remains_callable() {
    on_exit(-7);
}
