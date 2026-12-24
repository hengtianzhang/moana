//! Convert the return value of the program entry point to an exit status.

use moa_types::newtype;

newtype! {
    /// A signed 32-bit exit status is passed to the exit callback.
    pub struct ExitCode(i32);
}

impl ExitCode {
    /// Program exits with failure.
    pub const FAILURE: Self = Self::from(1);
    /// Program exits successfully.
    pub const SUCCESS: Self = Self::from(0);
}

impl From<i32> for ExitCode {
    fn from(code: i32) -> Self {
        Self::from(code)
    }
}

impl Termination for ExitCode {
    fn report(self) -> ExitCode {
        self
    }
}

/// A type that can be returned from the program entry point and converted to an exit status.
///
/// `Result<T, ExitCode>` can serve as an entry return type when `T: Termination`. On success,
/// invoke the `report` method recursively. On error, directly use the exit status from it.
pub trait Termination {
    /// Convert the return value of the program entry point to an exit status.
    fn report(self) -> ExitCode;
}

impl Termination for () {
    fn report(self) -> ExitCode {
        ExitCode::SUCCESS
    }
}

impl Termination for ! {
    fn report(self) -> ExitCode {
        self
    }
}

impl<T: Termination> Termination for Result<T, ExitCode> {
    fn report(self) -> ExitCode {
        match self {
            Ok(value) => value.report(),
            Err(code) => code,
        }
    }
}
