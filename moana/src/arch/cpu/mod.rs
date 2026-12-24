//! This core handles processor capabilities, floating-point and debugging
//! states, and cache maintenance.

mod cache;
mod debug;
mod features;
mod fp;
mod halt;
mod pmu;
mod word;

pub(crate) use cache::{
    cache_batch_end, cache_uses_va, check_user_cache_maintenance, clean_data,
    clean_invalidate_data, invalidate_data, unify_instruction,
};
pub(crate) use debug::{
    DebugControl, DebugRegisterState, INSTRUCTION_BYTES, read_debug_slots, watchpoint_base,
};
pub(super) use debug::{DebugException, debug_exception};
pub(crate) use features::{Ctr, Isar0, Isar1, Pfr0, asid_bits, check_pan};
pub(crate) use fp::FpRegisterState;
pub(super) use fp::fp_exception;
pub use halt::__halt;
pub(crate) use pmu::{PMU_CYCLE_COUNTER, PmuRegisterState, check_pmu};
pub(crate) use word::word_to_usize;
