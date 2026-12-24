//! Kernel, user and resume page tables during boot.

mod builder;
mod kernel;
mod user;

pub(super) use kernel::{init_paging, init_resume_idmap};
pub(super) use user::{RootPages, init_root_vspace};
