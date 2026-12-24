//! `CNode` slot operations.
//!
//! MR0–MR3 are passed directly via registers. All other parameters and accompanying capability are
//! written to the current thread's IPC buffer.
//! Successfully reply with no message. On failure, extract details via error code and directly
//! place them in the return value.

pub use moa_uapi::{CAP_ADDRESS_BITS, CNode, CapData, CapRights};
use moa_uapi::{CNodeOp, Cap, IpcBuffer, MessageInfo};

use super::error::{Result, decode_status};
use crate::ipc::{self, call2_4, call4_4};

/// A slot or child node addressed relative to a `CNode` root capability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapPath {
    /// Find the root capability.
    pub root: Cap<CNode>,
    /// Slot index.
    pub index: u64,
    /// Parse the number of index bits, with the full address using [`CAP_ADDRESS_BITS`].
    pub depth: u64,
}

/// Derive a capability to a target empty slot and restrict privileges by mask.
///
/// # Errors
///
/// See [`CNodeOp::Copy`].
///
/// # Safety
///
/// Initialize the caller's TLS and IPC buffer. The TLS pointer and kernel binding must refer to the
/// same buffer. Keep the buffer readable, writable and exclusively accessible throughout the call.
/// Avoid conflicting references and aliasing mappings. Capability operations must not corrupt live
/// Rust memory, references, or thread execution context.
#[inline]
pub unsafe fn cnode_copy(dest: &CapPath, src: &CapPath, rights: CapRights) -> Result<()> {
    // SAFETY: The caller owns the buffer exclusively. This borrow ends before the syscall.
    unsafe {
        let buffer = IpcBuffer::from_ptr(ipc::ipc_buffer());
        buffer.set_mr(4, rights.value());
        buffer.set_cap(0, src.root);
    }
    let info = MessageInfo::with_caps(CNodeOp::Copy.value(), 1, 5);
    // SAFETY: The caller guarantees valid capabilities and a bound IPC buffer.
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { call4_4(dest.root.erase(), info, dest.index, dest.depth, src.index, src.depth) };
    // SAFETY: The buffer remains valid and exclusive while error decoding reads MR4.
    unsafe { decode_status!(info, mr0, mr1, mr2, mr3) }
}

/// Derive and downgrade, while setting the additional data of the new capability.
///
/// # Errors
///
/// See [`CNodeOp::Mint`].
///
/// # Safety
///
/// Same as [`cnode_copy`].
#[inline]
pub unsafe fn cnode_mint(
    dest: &CapPath,
    src: &CapPath,
    rights: CapRights,
    data: CapData,
) -> Result<()> {
    // SAFETY: The caller owns the buffer exclusively. This borrow ends before the syscall.
    unsafe {
        let buffer = IpcBuffer::from_ptr(ipc::ipc_buffer());
        buffer.set_mr(4, rights.value());
        buffer.set_mr(5, data.value());
        buffer.set_cap(0, src.root);
    }
    let info = MessageInfo::with_caps(CNodeOp::Mint.value(), 1, 6);
    // SAFETY: The caller guarantees valid capabilities and a bound IPC buffer.
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { call4_4(dest.root.erase(), info, dest.index, dest.depth, src.index, src.depth) };
    // SAFETY: The buffer remains valid and exclusive while error decoding reads MR4.
    unsafe { decode_status!(info, mr0, mr1, mr2, mr3) }
}

/// Move the source capability into the target empty slot.
///
/// # Errors
///
/// See [`CNodeOp::Move`].
///
/// # Safety
///
/// Same as [`cnode_copy`].
#[inline]
pub unsafe fn cnode_move(dest: &CapPath, src: &CapPath) -> Result<()> {
    // SAFETY: The caller owns the buffer exclusively. This borrow ends before the syscall.
    unsafe { IpcBuffer::from_ptr(ipc::ipc_buffer()).set_cap(0, src.root) };
    let info = MessageInfo::with_caps(CNodeOp::Move.value(), 1, 4);
    // SAFETY: The caller guarantees valid capabilities and a bound IPC buffer.
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { call4_4(dest.root.erase(), info, dest.index, dest.depth, src.index, src.depth) };
    // SAFETY: The buffer remains valid and exclusive while error decoding reads MR4.
    unsafe { decode_status!(info, mr0, mr1, mr2, mr3) }
}

/// Move capability, while updating associated data.
///
/// # Errors
///
/// See [`CNodeOp::Mutate`].
///
/// # Safety
///
/// Same as [`cnode_copy`].
#[inline]
pub unsafe fn cnode_mutate(dest: &CapPath, src: &CapPath, data: CapData) -> Result<()> {
    // SAFETY: The caller owns the buffer exclusively. This borrow ends before the syscall.
    unsafe {
        let buffer = IpcBuffer::from_ptr(ipc::ipc_buffer());
        buffer.set_mr(4, data.value());
        buffer.set_cap(0, src.root);
    }
    let info = MessageInfo::with_caps(CNodeOp::Mutate.value(), 1, 5);
    // SAFETY: The caller guarantees valid capabilities and a bound IPC buffer.
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { call4_4(dest.root.erase(), info, dest.index, dest.depth, src.index, src.depth) };
    // SAFETY: The buffer remains valid and exclusive while error decoding reads MR4.
    unsafe { decode_status!(info, mr0, mr1, mr2, mr3) }
}

/// Move the middle slot to the destination slot, then move the source slot to the middle slot.
///
/// # Errors
///
/// See [`CNodeOp::Rotate`].
///
/// # Safety
///
/// Same as [`cnode_copy`].
#[inline]
pub unsafe fn cnode_rotate(
    dest: &CapPath,
    pivot: &CapPath,
    pivot_data: CapData,
    src: &CapPath,
    src_data: CapData,
) -> Result<()> {
    // SAFETY: The caller owns the buffer exclusively. This borrow ends before the syscall.
    unsafe {
        let buffer = IpcBuffer::from_ptr(ipc::ipc_buffer());
        buffer.set_mr(4, pivot.depth);
        buffer.set_mr(5, src_data.value());
        buffer.set_mr(6, src.index);
        buffer.set_mr(7, src.depth);
        buffer.set_cap(0, pivot.root);
        buffer.set_cap(1, src.root);
    }
    let info = MessageInfo::with_caps(CNodeOp::Rotate.value(), 2, 8);
    // SAFETY: The caller guarantees valid capabilities and a bound IPC buffer.
    let (_, info, mr0, mr1, mr2, mr3) = unsafe {
        call4_4(dest.root.erase(), info, dest.index, dest.depth, pivot_data.value(), pivot.index)
    };
    // SAFETY: The buffer remains valid and exclusive while error decoding reads MR4.
    unsafe { decode_status!(info, mr0, mr1, mr2, mr3) }
}

/// Remove a capability and clear its slot.
///
/// # Errors
///
/// See [`CNodeOp::Delete`].
///
/// # Safety
///
/// Same as [`cnode_copy`].
#[inline]
pub unsafe fn cnode_delete(slot: &CapPath) -> Result<()> {
    let info = MessageInfo::new(CNodeOp::Delete.value(), 2);
    // SAFETY: The caller guarantees valid capabilities and a bound IPC buffer.
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { call2_4(slot.root.erase(), info, slot.index, slot.depth) };
    // SAFETY: The buffer remains valid and exclusive while error decoding reads MR4.
    unsafe { decode_status!(info, mr0, mr1, mr2, mr3) }
}

/// Remove revocable derived descendants of the target capability.
///
/// # Errors
///
/// See [`CNodeOp::Revoke`].
///
/// # Safety
///
/// Same as [`cnode_copy`].
#[inline]
pub unsafe fn cnode_revoke(slot: &CapPath) -> Result<()> {
    let info = MessageInfo::new(CNodeOp::Revoke.value(), 2);
    // SAFETY: The caller guarantees valid capabilities and a bound IPC buffer.
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { call2_4(slot.root.erase(), info, slot.index, slot.depth) };
    // SAFETY: The buffer remains valid and exclusive while error decoding reads MR4.
    unsafe { decode_status!(info, mr0, mr1, mr2, mr3) }
}

/// Cancel pending sends matching the specified endpoint and badge.
///
/// # Errors
///
/// See [`CNodeOp::CancelBadgedSends`].
///
/// # Safety
///
/// Same as [`cnode_copy`].
#[inline]
pub unsafe fn cnode_cancel_badged_sends(slot: &CapPath) -> Result<()> {
    let info = MessageInfo::new(CNodeOp::CancelBadgedSends.value(), 2);
    // SAFETY: The caller guarantees valid capabilities and a bound IPC buffer.
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { call2_4(slot.root.erase(), info, slot.index, slot.depth) };
    // SAFETY: The buffer remains valid and exclusive while error decoding reads MR4.
    unsafe { decode_status!(info, mr0, mr1, mr2, mr3) }
}
