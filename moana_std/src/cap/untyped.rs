//! Derive kernel objects from untyped memory.

use moa_uapi::{Cap, IpcBuffer, MessageInfo};
pub use moa_uapi::{ObjectType, Untyped, UntypedOp};

use super::cnode::CapPath;
use super::error::{Error, Result, decode_status};
use crate::ipc::{self, call4_4};

/// Create an object from `Untyped` and place the new capability into the consecutive empty slots of
/// the target `CNode`.
///
/// `dest` locates the `CNode` of the receiving capability, `offset` and `count` specify the start
/// and number of consecutive slots.
/// Successfully returns the byte offset from the source untyped physical start to the end of this
/// batch object, including alignment padding.
///
/// # Errors
///
/// Returns a capability error when parameters, empty slots, or memory do not satisfy the
/// requirements of [`UntypedOp::Retype`].
/// Returns [`Error::InvalidReply`] if the reply does not contain exactly one message word.
///
/// # Safety
///
/// Initialize the caller's TLS and IPC buffer. The TLS pointer and kernel binding must refer to the
/// same buffer. Keep the buffer readable, writable and exclusively accessible throughout the call.
/// Avoid conflicting references and aliasing mappings. Object creation and memory reuse must not
/// corrupt live Rust memory, references, or thread execution contexts.
#[inline]
pub unsafe fn untyped_retype(
    untyped: Cap<Untyped>,
    ty: ObjectType,
    object_arg: u64,
    dest: &CapPath,
    offset: u64,
    count: u64,
    alignment: u64,
) -> Result<u64> {
    // SAFETY: The caller owns the buffer exclusively. This borrow ends before the syscall.
    unsafe {
        let buffer = IpcBuffer::from_ptr(ipc::ipc_buffer());
        buffer.set_mr(4, offset);
        buffer.set_mr(5, count);
        buffer.set_mr(6, alignment);
        buffer.set_cap(0, dest.root);
    }
    let info = MessageInfo::with_caps(UntypedOp::Retype.value(), 1, 7);
    // SAFETY: The caller guarantees valid capabilities and a bound IPC buffer.
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { call4_4(untyped.erase(), info, ty.value(), object_arg, dest.index, dest.depth) };
    // SAFETY: The buffer remains valid and exclusive while error decoding reads MR4.
    unsafe {
        decode_status!(info, mr0, mr1, mr2, mr3 => {
            if info.nr_mrs() == 1 {
                Ok(mr0)
            } else {
                Err(Error::InvalidReply)
            }
        })
    }
}
