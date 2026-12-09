//! 启动阶段的内核、用户和恢复页表。

mod builder;
mod kernel;
mod user;

pub(super) use kernel::{init_paging, init_resume_idmap};
pub(super) use user::{RootPages, init_root_vspace};
