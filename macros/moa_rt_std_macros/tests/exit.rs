//! The exit macro tests the public interface with host-retained callbacks and signatures.

#[moa_rt_std_macros::exit]
fn on_exit(code: i32) -> ! {
    panic!("exit code {code}")
}

#[test]
#[should_panic(expected = "exit code -7")]
fn exit_handler_remains_callable() {
    on_exit(-7);
}
