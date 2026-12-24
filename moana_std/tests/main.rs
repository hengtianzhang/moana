//! Signature verification at user entry and exit state transition.

use moana_std::boot::bootarg;
use moana_std::{ExitCode, Termination};

#[moana_std::main]
fn without_argument() -> ! {
    panic!("entry without argument")
}

#[moana_std::main]
#[allow(non_snake_case)]
const fn AppMain() {}

#[moana_std::main]
const fn code_entry() -> ExitCode {
    ExitCode::from(-3)
}

#[moana_std::main]
fn result_entry() -> Result<ExitCode, ExitCode> {
    let code = i32::try_from(bootarg()).map_err(|_| ExitCode::from(-7))?;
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
fn returning_entries_keep_their_signatures() {
    let unit: fn() = AppMain;
    unit();
    assert_eq!(().report(), ExitCode::SUCCESS);
    assert_eq!(Result::<(), ExitCode>::Ok(()).report(), ExitCode::SUCCESS);
    assert_eq!(code_entry().report().value(), -3);
    assert_eq!(result_entry().report(), ExitCode::SUCCESS);
    assert_eq!(Result::<(), ExitCode>::Err(ExitCode::from(-7)).report().value(), -7);
    assert_eq!(custom_entry().report().value(), 2);
}
