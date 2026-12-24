//! Page mapping, address lookup, and cache management for physical pages.
//!
//! The `start` and `end` values for cache maintenance are byte offsets within a page, representing
//! a non-empty half-open interval.
//! Operations are performed on a cache line basis, and adjacent bytes within the same cache line
//! containing the endpoint may also be affected.

use moa_uapi::{Cap, CapRights, FrameOp, IpcBuffer, MessageInfo, VSpace};
pub use moa_uapi::{Frame, PhysAddr, VmAttributes};

use super::error::{Result, decode_status};
use crate::ipc::{self, call0_0, call0_1, call2_4, call3_4};

/// Establish or update a physical page mapping.
///
/// Rights limits read/write permissions, attr specifies memory type and execution restrictions.
///
/// # Errors
///
/// See [`FrameOp::Map`].
///
/// # Safety
///
/// Initialize the caller's TLS and IPC buffer. The TLS pointer and kernel binding must refer to the
/// same buffer. Keep the buffer readable, writable and exclusively accessible throughout the call.
/// Avoid conflicting references and aliasing mappings. Changes to mappings, permissions, and memory
/// attributes must not corrupt live Rust memory, references, or thread execution contexts.
#[inline]
pub unsafe fn page_map(
    frame: Cap<Frame>,
    vspace: Cap<VSpace>,
    vaddr: u64,
    rights: CapRights,
    attr: VmAttributes,
) -> Result<()> {
    // SAFETY: The caller owns the buffer exclusively. This borrow ends before the syscall.
    unsafe { IpcBuffer::from_ptr(ipc::ipc_buffer()).set_cap(0, vspace) };
    let info = MessageInfo::with_caps(FrameOp::Map.value(), 1, 3);
    // SAFETY: The caller ensures the mapping and IPC buffer binding are valid.
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { call3_4(frame.erase(), info, vaddr, rights.value(), attr.value()) };
    // SAFETY: The buffer remains valid and exclusive while error decoding reads MR4.
    unsafe { decode_status!(info, mr0, mr1, mr2, mr3) }
}

/// Unmap the mapping of this capability record.
///
/// # Errors
///
/// See [`FrameOp::Unmap`].
///
/// # Safety
///
/// `frame` must point to a valid `Frame` capability. Do not remove the mappings currently
/// referenced by the existing code, stack, TLS, IPC buffer, or live references.
#[inline]
pub unsafe fn page_unmap(frame: Cap<Frame>) -> Result<()> {
    let info = MessageInfo::new(FrameOp::Unmap.value(), 0);
    // SAFETY: The caller guarantees that the target supports this ABI operation.
    let (_, info) = unsafe { call0_0(frame.erase(), info) };
    decode_status!(info)
}

/// Read the starting address of a physical page.
///
/// The success value is directly read from reply MR0 and is not written back to the IPC buffer.
///
/// # Errors
///
/// See [`FrameOp::GetAddress`].
///
/// # Safety
///
/// `frame` must point to a valid `Frame` capability.
#[inline]
pub unsafe fn page_get_address(frame: Cap<Frame>) -> Result<PhysAddr> {
    let info = MessageInfo::new(FrameOp::GetAddress.value(), 0);
    // SAFETY: The caller guarantees that the target supports this ABI operation.
    let (_, info, mr0) = unsafe { call0_1(frame.erase(), info) };
    decode_status!(info => Ok(PhysAddr::from(mr0)))
}

/// Write dirty data within a specified page-range back to a consistency point.
///
/// start, end are byte offsets within a page.
///
/// # Errors
///
/// See [`FrameOp::CleanData`].
///
/// # Safety
///
/// Same as [`page_map`]'s TLS and IPC buffer requirements.
/// The caller must coordinate cache line accesses on other CPUs and devices, and maintain Rust
/// memory and reference invariants.
#[inline]
pub unsafe fn page_clean_data(frame: Cap<Frame>, start: u64, end: u64) -> Result<()> {
    let info = MessageInfo::new(FrameOp::CleanData.value(), 2);
    // SAFETY: The caller ensures the cache range and IPC buffer binding are valid.
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { call2_4(frame.erase(), info, start, end) };
    // SAFETY: The buffer remains valid and exclusive while error decoding reads MR4.
    unsafe { decode_status!(info, mr0, mr1, mr2, mr3) }
}

/// Invalidate data cache for a specified page-range.
///
/// start, end are byte offsets within a page.
///
/// # Errors
///
/// See [`FrameOp::InvalidateData`].
///
/// # Safety
///
/// Same as [`page_clean_data`]. Discarding dirty data must not corrupt live
/// Rust values or references.
#[inline]
pub unsafe fn page_invalidate_data(frame: Cap<Frame>, start: u64, end: u64) -> Result<()> {
    let info = MessageInfo::new(FrameOp::InvalidateData.value(), 2);
    // SAFETY: The caller ensures the cache range and IPC buffer binding are valid.
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { call2_4(frame.erase(), info, start, end) };
    // SAFETY: The buffer remains valid and exclusive while error decoding reads MR4.
    unsafe { decode_status!(info, mr0, mr1, mr2, mr3) }
}

/// Write back and invalidate the specified page-range data cache.
///
/// start, end are byte offsets within a page.
///
/// # Errors
///
/// See [`FrameOp::CleanInvalidateData`].
///
/// # Safety
///
/// Same as [`page_clean_data`].
#[inline]
pub unsafe fn page_clean_invalidate_data(frame: Cap<Frame>, start: u64, end: u64) -> Result<()> {
    let info = MessageInfo::new(FrameOp::CleanInvalidateData.value(), 2);
    // SAFETY: The caller ensures the cache range and IPC buffer binding are valid.
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { call2_4(frame.erase(), info, start, end) };
    // SAFETY: The buffer remains valid and exclusive while error decoding reads MR4.
    unsafe { decode_status!(info, mr0, mr1, mr2, mr3) }
}

/// Write data to a unified point and invalidate the corresponding instruction cache.
///
/// start, end are byte offsets within a page.
///
/// # Errors
///
/// See [`FrameOp::UnifyInstruction`].
///
/// # Safety
///
/// Same as [`page_clean_data`]. The caller must synchronize code modifications and execution to
/// ensure the fetched instructions are valid.
#[inline]
pub unsafe fn page_unify_instruction(frame: Cap<Frame>, start: u64, end: u64) -> Result<()> {
    let info = MessageInfo::new(FrameOp::UnifyInstruction.value(), 2);
    // SAFETY: The caller ensures the cache range and IPC buffer binding are valid.
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { call2_4(frame.erase(), info, start, end) };
    // SAFETY: The buffer remains valid and exclusive while error decoding reads MR4.
    unsafe { decode_status!(info, mr0, mr1, mr2, mr3) }
}
