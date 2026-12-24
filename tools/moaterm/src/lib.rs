//! Progress reporting and process execution for host tools.
//!
//! The [`Runner`] executes each [`Step`] in order. It stops at the first failure and counts the
//! remaining steps as skipped.
//!
//! By default, each step has a log. Terminals show progress, elapsed time and results. Failures
//! include a diagnostic summary and the log path. Redirected output uses plain text.
//!
//! Verbose mode streams child process output and messages from in-process operations directly.

mod capture;
mod display;
mod runner;
mod summary;

pub use runner::{Report, Runner, Step, StepOutput};
