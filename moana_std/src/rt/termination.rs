//! 将程序入口的返回值转换为退出状态。

use core::convert::Infallible;

use moa_types::newtype;

newtype! {
    /// 传给退出回调的有符号 32 位退出状态。
    pub struct ExitCode(i32);
}

impl ExitCode {
    /// 程序失败退出。
    pub const FAILURE: Self = Self::from(1);
    /// 程序成功退出。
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

/// 可从程序入口返回并转换为退出状态的类型。
///
/// `Result<T, ExitCode>` 在 `T: Termination` 时可作为入口返回类型。
/// 成功值调用自身的 `report`，错误分支直接使用其中的退出状态。
pub trait Termination {
    /// 将程序入口的返回值转换为退出状态。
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

impl Termination for Infallible {
    fn report(self) -> ExitCode {
        match self {}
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
