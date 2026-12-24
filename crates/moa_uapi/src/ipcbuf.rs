//! Layout and access rules for the per-thread IPC buffer.

use core::mem::{align_of, size_of};

use moa_sizes::Sizes;

use crate::{AnyObject, Badge, CNode, Cap};

/// Per-thread IPC buffer, 1 KiB in size and aligned to 1 KiB.
///
/// # Message words
///
/// An ordinary IPC transfer carries up to 122 words. MR0–MR3 travel in `x2`–`x5`. MR4–MR121 use
/// `msg[4..122]`, so each word keeps its MR index. The kernel leaves `msg[0..4]` untouched.
/// Stubs that use those slots for staging must copy the values to or from registers explicitly.
///
/// TCB and FP register operations access `msg[start..start + count]` directly. Those transfers
/// include the first four slots whenever the requested range covers them.
///
/// # Mapping and ownership
///
/// The kernel sets up the root task's buffer at boot. For other threads, map a
/// [`Frame`](crate::Frame) and supply its capability and the buffer's user address to the TCB.
/// The kernel accesses that same physical storage through its own mapping.
///
/// Use [`init`](Self::init) to zero new storage or [`from_ptr`](Self::from_ptr) to borrow an
/// existing message in place. Neither operation allocates, creates a mapping, binds a thread or
/// provides synchronization. Keep the mapping valid and end all conflicting borrows before the
/// kernel accesses the buffer.
// `repr(align)` accepts only integer literal values. The trailing assertion verifies that it is
// consistent with `usize::SZ_1K`.
#[repr(C, align(1024))]
#[derive(Debug)]
pub struct IpcBuffer {
    /// Message words at `0x000`, indexed by MR number. See the rules for MR0–MR3 above.
    pub msg: [u64; 122],
    /// Capability addresses or unwrapped badges at `0x3d0`.
    pub caps_or_badges: [u64; 3],
    /// The [`CNode`] capability address of the receiver slot at offset `0x3e8`.
    pub receive_cnode: Cap<CNode>,
    /// Index of the receiver slot, offset `0x3f0`.
    pub receive_index: u64,
    /// Number of index bits to resolve, at `0x3f8`.
    pub receive_depth: u64,
}

impl IpcBuffer {
    /// Byte alignment requirements for the buffer.
    pub const ALIGN: usize = usize::SZ_1K;
    /// Number of bytes in the buffer.
    pub const SIZE: usize = usize::SZ_1K;

    /// Borrow a mapped buffer without clearing its contents.
    ///
    /// # Safety
    ///
    /// `ptr` must be non-null, aligned to [`ALIGN`](Self::ALIGN), and point to a fully initialized
    /// buffer. During the lifetime of the reference, the mapping must remain readable and writable,
    /// and the caller must have exclusive access to this physical memory, including its other alias
    /// mappings. No concurrent kernel access or conflicting Rust references are allowed. User space
    /// borrowing must be completed before any system call that might access this buffer is issued.
    #[inline(always)]
    pub const unsafe fn from_ptr<'a>(ptr: *mut Self) -> &'a mut Self {
        // SAFETY: The caller guarantees complete initialization, valid mapping, alignment, and
        // returns a reference with exclusive access valid within the lifetime.
        unsafe { &mut *ptr }
    }

    /// Zero the buffer in place and borrow it exclusively.
    ///
    /// Write exactly [`SIZE`](Self::SIZE) bytes without a temporary buffer.
    /// Before receiving a capability, the caller must set the receive path via
    /// [`set_receive_path`](Self::set_receive_path).
    ///
    /// # Safety
    ///
    /// Except that the buffer is not yet initialized, `ptr` must satisfy all requirements of
    /// [`from_ptr`](Self::from_ptr). Exclusive access to the entire writable memory region is
    /// required during the call. Existing content will be overwritten.
    #[inline]
    pub const unsafe fn init<'a>(ptr: *mut Self) -> &'a mut Self {
        // SAFETY: The caller guarantees that the entire memory region is writable and exclusively
        // owned. All zero-initialized field patterns are valid.
        unsafe {
            ptr.write_bytes(0, 1);
            Self::from_ptr(ptr)
        }
    }

    /// Read `msg[index]` from memory, even for MR0–MR3.
    ///
    /// # Panics
    ///
    /// Panics if `index >= 122`.
    #[inline(always)]
    pub const fn mr(&self, index: usize) -> u64 {
        self.msg[index]
    }

    /// Write `msg[index]` in memory without updating the corresponding message register.
    ///
    /// # Panics
    ///
    /// Panics if `index >= 122`.
    #[inline(always)]
    pub const fn set_mr(&mut self, index: usize, value: u64) {
        self.msg[index] = value;
    }

    /// Read a capability address without checking its type or rights.
    ///
    /// # Panics
    ///
    /// Panics if `index >= 3`.
    #[inline(always)]
    pub const fn cap(&self, index: usize) -> Cap<AnyObject> {
        Cap::from(self.caps_or_badges[index])
    }

    /// Set the capability address to be sent along with the message. The message header's
    /// `extra_caps` is filled in by the caller.
    ///
    /// # Panics
    ///
    /// Panics if `index >= 3`.
    #[inline(always)]
    pub const fn set_cap<T>(&mut self, index: usize, cap: Cap<T>) {
        self.caps_or_badges[index] = cap.value();
    }

    /// Read a shared slot as a badge. Check bit `index` in `caps_unwrapped` first.
    ///
    /// # Panics
    ///
    /// Panics if `index >= 3`.
    #[inline(always)]
    pub const fn badge(&self, index: usize) -> Badge {
        Badge::from(self.caps_or_badges[index])
    }

    /// Store an unwrapped badge. The caller must set the matching bit in `caps_unwrapped`.
    ///
    /// # Panics
    ///
    /// Panics if `index >= 3`.
    #[inline(always)]
    pub const fn set_badge(&mut self, index: usize, badge: Badge) {
        self.caps_or_badges[index] = badge.value();
    }

    /// Return the root, index and lookup depth of the receive slot.
    #[inline(always)]
    pub const fn receive_path(&self) -> (Cap<CNode>, u64, u64) {
        (self.receive_cnode, self.receive_index, self.receive_depth)
    }

    /// Set the receive path without resolving it.
    #[inline(always)]
    pub const fn set_receive_path(&mut self, cnode: Cap<CNode>, index: u64, depth: u64) {
        self.receive_cnode = cnode;
        self.receive_index = index;
        self.receive_depth = depth;
    }
}

const _: () = {
    assert!(size_of::<IpcBuffer>() == IpcBuffer::SIZE);
    assert!(align_of::<IpcBuffer>() == IpcBuffer::ALIGN);
};
