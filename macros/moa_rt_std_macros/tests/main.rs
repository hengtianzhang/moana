//! 用户入口宏在宿主保留函数及签名的公开接口测试。

#[moa_rt_std_macros::main]
fn without_argument() -> ! {
    panic!("entry without argument")
}

#[moa_rt_std_macros::main]
fn with_argument(argument: usize) -> ! {
    panic!("entry argument {argument}")
}

#[test]
#[should_panic(expected = "entry without argument")]
fn no_argument_entry_remains_callable() {
    without_argument();
}

#[test]
#[should_panic(expected = "entry argument 42")]
fn argument_entry_keeps_its_signature() {
    with_argument(42);
}

#[moa_rt_std_macros::main]
const fn unit_entry() {}

#[moa_rt_std_macros::main]
const fn argument_unit_entry(_argument: usize) {}

#[moa_rt_std_macros::main]
const fn code_entry() -> i32 {
    -7
}

#[moa_rt_std_macros::main]
fn argument_code_entry(argument: usize) -> i32 {
    i32::try_from(argument).unwrap()
}

#[moa_rt_std_macros::exit]
fn on_exit(code: i32) -> ! {
    panic!("exit code {code}")
}

#[test]
fn returning_entries_keep_their_signatures() {
    let unit: fn() = unit_entry;
    let argument_unit: fn(usize) = argument_unit_entry;
    unit();
    argument_unit(42);
    assert_eq!(code_entry(), -7);
    assert_eq!(argument_code_entry(42), 42);
}

#[test]
#[should_panic(expected = "exit code -7")]
fn exit_handler_remains_callable() {
    on_exit(-7);
}
