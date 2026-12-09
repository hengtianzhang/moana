//! 本核休眠、下线与掉电恢复。

mod resume;
mod suspend;

pub use resume::__resume;
pub(crate) use suspend::{PowerState, SleepMode, sleep};
