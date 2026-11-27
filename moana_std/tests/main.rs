//! 用户入口的签名检查与退出状态转换。

use moana_std::{ExitCode, Termination};

#[moana_std::main]
fn without_argument() -> ! {
    panic!("entry without argument")
}

#[moana_std::main]
fn with_argument(argument: usize) -> ! {
    panic!("entry argument {argument}")
}

#[moana_std::main]
#[allow(non_snake_case)]
const fn AppMain() {}

#[moana_std::main]
const fn argument_unit_entry(_argument: usize) {}

#[moana_std::main]
const fn code_entry() -> ExitCode {
    ExitCode::from(-3)
}

#[moana_std::main]
fn result_entry(argument: usize) -> Result<ExitCode, ExitCode> {
    let code = i32::try_from(argument).map_err(|_| ExitCode::from(-7))?;
    Ok(code.into())
}

struct CustomExit;

impl Termination for CustomExit {
    fn report(self) -> ExitCode {
        ExitCode::from(2)
    }
}

#[moana_std::main]
fn custom_entry() -> impl Termination {
    CustomExit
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

#[test]
fn returning_entries_keep_their_signatures() {
    let unit: fn() = AppMain;
    let argument_unit: fn(usize) = argument_unit_entry;
    unit();
    argument_unit(42);
    assert_eq!(().report(), ExitCode::SUCCESS);
    assert_eq!(Result::<(), ExitCode>::Ok(()).report(), ExitCode::SUCCESS);
    assert_eq!(code_entry().report().value(), -3);
    assert_eq!(result_entry(42).report().value(), 42);
    assert_eq!(result_entry(usize::MAX).report().value(), -7);
    assert_eq!(custom_entry().report().value(), 2);
}
