//! User program startup and shutdown handling.

mod startup;
mod termination;

pub use startup::{__prepare_tls, __start, __tls_base};
pub use termination::{ExitCode, Termination};
