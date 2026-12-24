//! Kernel boot.

mod boot;
mod layout;
mod memblock;
mod paging;
mod root;
mod state;

pub(crate) use boot::{boot_panic, start_kernel};
