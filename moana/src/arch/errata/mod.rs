// SPDX-License-Identifier: Apache-2.0
//! Kernel workarounds for processor errata and mitigations for speculative execution.

mod branch_predictor;
mod spectre_v1;
mod ssbd;

pub(crate) use branch_predictor::ErrataState;
pub(crate) use spectre_v1::{
    mask_index_for_speculation, mask_pointer_for_speculation, speculation_barrier,
};
pub(crate) use ssbd::check_ssbd;
