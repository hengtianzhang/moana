//! `GICv3` driver for the loader.

mod controller;
mod its;
mod its_tables;

pub(super) use controller::{GIC, GicV3};
pub(crate) use its::{boot_its, boot_its_count, init_its};
