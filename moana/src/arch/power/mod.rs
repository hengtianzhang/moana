//! Per-core suspend, offline and resume paths.

mod resume;
mod suspend;

pub use resume::__resume;
pub(crate) use suspend::{PowerState, SleepMode, sleep};
