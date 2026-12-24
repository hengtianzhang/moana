//! Error types for xtask.

use std::process::ExitStatus;
use std::{fmt, io, result};

/// Error in xtask.
pub(crate) enum XtaskError {
    /// Step failed. Reason output by `moaterm` to terminal.
    StepFailed,
    /// Child process terminates with failure: non-zero exit code, or terminated by signal.
    CommandFailed { cmd: String, status: ExitStatus },
    /// JSON parsing failed.
    Json(serde_json::Error),
    /// I/O failure (including failure to spawn child processes).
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

/// Uniform result type used internally by xtask.
pub(crate) type Result<T> = result::Result<T, XtaskError>;
