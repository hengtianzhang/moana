// SPDX-License-Identifier: Apache-2.0
//! 每核地址空间、页表与缓存维护。

mod address_space;
mod cache;
mod page_table;

pub(super) use address_space::VmState;
pub(crate) use cache::{CacheProgress, CacheTarget};
pub(crate) use page_table::{
    Mapping, Walk, clear_leaf, find_table_slot, install_entry, walk, walk_to_level,
};
