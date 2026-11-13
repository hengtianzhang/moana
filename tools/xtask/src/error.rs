//! xtask 的错误类型。

use std::process::ExitStatus;
use std::{fmt, io, result};

/// xtask 内部统一使用的结果类型。
pub(crate) type Result<T> = result::Result<T, XtaskError>;

/// xtask 的错误。
pub(crate) enum XtaskError {
    /// 有步骤失败；原因已由 `moaterm` 输出到终端。
    StepFailed,
    /// 子进程以失败状态结束：非零退出码，或被信号终止。
    CommandFailed { cmd: String, status: ExitStatus },
    /// JSON 解析失败。
    Json(serde_json::Error),
    /// I/O 失败（含无法启动子进程）。
    Io(io::Error),
}

impl fmt::Display for XtaskError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StepFailed => f.write_str("a step failed"),
            Self::CommandFailed { cmd, status } => write!(f, "command `{cmd}` failed ({status})"),
            Self::Json(e) => write!(f, "json parse error: {e}"),
            Self::Io(e) => write!(f, "io error: {e}"),
        }
    }
}

impl From<serde_json::Error> for XtaskError {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e)
    }
}

impl From<io::Error> for XtaskError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}
