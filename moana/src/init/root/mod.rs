//! 根任务的线程、初始能力与启动信息。

mod bootinfo;
mod cap;
mod task;

pub(super) use task::{init_root, prepare_root};
