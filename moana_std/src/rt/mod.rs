//! 用户程序启动与退出处理。

mod startup;
mod termination;

pub use startup::{__prepare_tls, __start, __tls_base};
pub use termination::{ExitCode, Termination};
