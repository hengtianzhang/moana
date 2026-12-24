//! Cache maintenance for address space.
//!
//! `start`, `end` are virtual addresses representing a non-empty half-open interval within the same
//! leaf mapping.
//! Operations are performed on a cache line basis, and adjacent bytes within the same cache line
//! containing the endpoint may also be affected.

pub use moa_uapi::VSpace;
use moa_uapi::{Cap, MessageInfo, VSpaceOp};

use super::error::{Result, decode_status};
use crate::ipc::call2_4;

/// Write dirty data cache back to a consistency point.
///
/// # Errors
///
/// See [`VSpaceOp::CleanData`].
///
/// # Safety
///
/// Initialize the caller's TLS and IPC buffer. The TLS pointer and kernel binding must refer to the
/// same buffer. Keep the buffer readable, writable and exclusively accessible throughout the call.
/// Avoid conflicting references and aliasing mappings. The caller must coordinate cache line
/// accesses on other CPUs and devices, and maintain Rust memory and reference invariants.
#[inline]
pub unsafe fn vspace_clean_data(vspace: Cap<VSpace>, start: u64, end: u64) -> Result<()> {
    let info = MessageInfo::new(VSpaceOp::CleanData.value(), 2);
    // SAFETY: The caller ensures the cache range and IPC buffer binding are valid.
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { call2_4(vspace.erase(), info, start, end) };
    // SAFETY: The buffer remains valid and exclusive while error decoding reads MR4.
    unsafe { decode_status!(info, mr0, mr1, mr2, mr3) }
}

/// Invalidate data cache.
///
/// # Errors
///
/// See [`VSpaceOp::InvalidateData`].
///
/// # Safety
///
/// Same as [`vspace_clean_data`]. Discarding dirty data must not corrupt live
/// Rust values or references.
#[inline]
pub unsafe fn vspace_invalidate_data(vspace: Cap<VSpace>, start: u64, end: u64) -> Result<()> {
    let info = MessageInfo::new(VSpaceOp::InvalidateData.value(), 2);
    // SAFETY: The caller ensures the cache range and IPC buffer binding are valid.
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { call2_4(vspace.erase(), info, start, end) };
    // SAFETY: The buffer remains valid and exclusive while error decoding reads MR4.
    unsafe { decode_status!(info, mr0, mr1, mr2, mr3) }
}

/// Write back dirty data and invalidate the data cache.
///
/// # Errors
///
/// See [`VSpaceOp::CleanInvalidateData`].
///
/// # Safety
///
/// Same as [`vspace_clean_data`].
#[inline]
pub unsafe fn vspace_clean_invalidate_data(
    vspace: Cap<VSpace>,
    start: u64,
    end: u64,
) -> Result<()> {
    let info = MessageInfo::new(VSpaceOp::CleanInvalidateData.value(), 2);
    // SAFETY: The caller ensures the cache range and IPC buffer binding are valid.
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { call2_4(vspace.erase(), info, start, end) };
    // SAFETY: The buffer remains valid and exclusive while error decoding reads MR4.
    unsafe { decode_status!(info, mr0, mr1, mr2, mr3) }
}

/// Write data to a unified point and invalidate the corresponding instruction cache.
///
/// # Errors
///
/// See [`VSpaceOp::UnifyInstruction`].
///
/// # Safety
///
/// Same as [`vspace_clean_data`]. The caller must synchronize code modifications and execution to
/// ensure retrieved instructions are valid.
#[inline]
pub unsafe fn vspace_unify_instruction(vspace: Cap<VSpace>, start: u64, end: u64) -> Result<()> {
    let info = MessageInfo::new(VSpaceOp::UnifyInstruction.value(), 2);
    // SAFETY: The caller ensures the cache range and IPC buffer binding are valid.
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { call2_4(vspace.erase(), info, start, end) };
    // SAFETY: The buffer remains valid and exclusive while error decoding reads MR4.
    unsafe { decode_status!(info, mr0, mr1, mr2, mr3) }
}
