// SPDX-License-Identifier: Apache-2.0
//! 能力编码、CSpace 寻址及能力生命周期。

mod cspace;
mod encoding;
mod lifecycle;

pub(crate) use cspace::{CSpaceLookup, CapabilitySlot, MdbNode, resolve_slot_at_depth};
pub(crate) use encoding::{Cap, CapabilityKind, RawCap};
pub(crate) use lifecycle::{mask_rights, update_data};
