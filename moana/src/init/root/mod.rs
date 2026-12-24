//! Root task thread, initial capability, and boot-time information.

mod bootinfo;
mod cap;
mod task;

pub(super) use task::{init_root, prepare_root};
