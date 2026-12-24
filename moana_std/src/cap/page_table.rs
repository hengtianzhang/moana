//! Attach and detach non-root page tables.

pub use moa_uapi::PageTable;
use moa_uapi::{Cap, IpcBuffer, MessageInfo, PageTableOp, VSpace};

use super::error::{Result, decode_status};
use crate::ipc::{self, call0_0, call1_4};

/// Attach the page table to the first missing level on the specified virtual address path.
///
/// # Errors
///
/// See [`PageTableOp::Map`].
///
/// # Safety
///
/// Initialize the caller's TLS and IPC buffer. The TLS pointer and kernel binding must refer to the
/// same buffer. Keep the buffer readable, writable and exclusively accessible throughout the call.
/// Avoid conflicting references and aliasing mappings. Page table operations must not corrupt live
/// Rust memory, references, or thread execution context.
#[inline]
pub unsafe fn page_table_map(pt: Cap<PageTable>, vspace: Cap<VSpace>, vaddr: u64) -> Result<()> {
    // SAFETY: The caller owns the buffer exclusively. This borrow ends before the syscall.
    unsafe { IpcBuffer::from_ptr(ipc::ipc_buffer()).set_cap(0, vspace) };
    let info = MessageInfo::with_caps(PageTableOp::Map.value(), 1, 1);
    // SAFETY: The caller guarantees a valid mapping request and a bound IPC buffer.
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { call1_4(pt.erase(), info, vaddr) };
    // SAFETY: The buffer remains valid and exclusive while error decoding reads MR4.
    unsafe { decode_status!(info, mr0, mr1, mr2, mr3) }
}

/// Detach the page table and clear its entries.
///
/// # Errors
///
/// See [`PageTableOp::Unmap`].
///
/// # Safety
///
/// `pt` must point to a valid `PageTable` capability. Do not remove the mappings currently
/// referenced by the existing code, stack, TLS, IPC buffer, or live references.
#[inline]
pub unsafe fn page_table_unmap(pt: Cap<PageTable>) -> Result<()> {
    let info = MessageInfo::new(PageTableOp::Unmap.value(), 0);
    // SAFETY: The caller guarantees that the target supports this ABI operation.
    let (_, info) = unsafe { call0_0(pt.erase(), info) };
    decode_status!(info)
}
