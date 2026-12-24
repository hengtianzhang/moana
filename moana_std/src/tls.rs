//! Static TLS template layout, in-place initialization, and read-only thread register access.

use core::{ptr, slice};

use crate::section;

unsafe extern "C" {
    // The address values of the absolute symbol respectively indicate TLS
    // alignment and data section size.
    static __tls_align: u8;
    static __tls_mem_size: u8;
}

/// Read the read-only custom value for the current thread, corresponding to
/// `UserContext.tpidrro_el0`.
#[inline(always)]
pub fn thread_rodata() -> u64 {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "") => {
            let value: u64;
            // SAFETY: EL0 has read access to this thread's read-only register.
            unsafe {
                core::arch::asm!(
                    "mrs {}, tpidrro_el0",
                    out(reg) value,
                    options(nomem, nostack, preserves_flags),
                );
            }
            value
        },
        _ => {
            unreachable!()
        },
    }
}

/// TLS region's effective alignment and total size.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TlsLayout {
    pub(crate) align: usize,
    pub(crate) size: usize,
}

impl TlsLayout {
    const fn new(memory_size: usize, align: usize) -> Self {
        // The linker provides alignment of at least 16, equal to the size of the
        // ABI header after alignment.
        Self { align, size: align + memory_size }
    }

    /// Calculate the region layout from the current image's TLS size and alignment.
    pub(crate) fn current() -> Self {
        let memory_size = &raw const __tls_mem_size as usize;
        let align = &raw const __tls_align as usize;
        Self::new(memory_size, align)
    }

    /// Area must satisfy the layout's capacity and alignment requirements, be exclusively writable,
    /// and be separated from the template.
    /// Template length must not exceed the size of the TLS data section in this layout.
    const unsafe fn init(&self, data: &[u8], area: *mut u8) -> *mut u8 {
        // SAFETY: The caller guarantees that the storage is valid, non-overlapping, and satisfies
        // layout boundaries.
        unsafe {
            ptr::write_bytes(area, 0, self.align);
            let block = area.add(self.align);
            ptr::copy_nonoverlapping(data.as_ptr(), block, data.len());
            ptr::write_bytes(block.add(data.len()), 0, self.size - self.align - data.len());
        }
        area
    }
}

/// Template and thread-private region layout initialized. No memory allocated.
///
/// TP points to a 16-byte ABI header. TLS data is located at the ceiling of TP + 16, aligned to a
/// word boundary.
/// Supports TLS alignment beyond 16 bytes. Each thread copies the template and zero-initializes the
/// remaining region.
/// Threads using the same image obtain the template layout via [`current`](Self::current).
/// The creator uses [`init`](Self::init) to prepare the storage, then configures the target
/// thread's registers.
/// Before the target thread is restored, write TP via
/// [`tcb_write_registers`](crate::cap::tcb_write_registers).
/// The target thread can only be started after the TLS area, PC, SP, and TP are all ready.
/// After a thread starts using native TLS, the TP remains unchanged. During context switch, only
/// the same TP for that thread is saved and restored.
#[derive(Clone, Copy, Debug)]
pub struct TlsImage {
    data: &'static [u8],
    layout: TlsLayout,
}

impl TlsImage {
    /// Number of bytes in the entire region, including ABI header and alignment padding.
    pub const fn size(&self) -> usize {
        self.layout.size
    }

    /// Alignment requirements for the base address of the region and the TP.
    pub const fn align(&self) -> usize {
        self.layout.align
    }

    /// Initialize a specified region and return TP, without modifying the current thread pointer,
    /// for the creator to prepare the target thread's TLS.
    /// The return value uses the caller's virtual address. When crossing address spaces, it must be
    /// converted to the mapping address of the target thread.
    /// The creator uses the returned TP configuration to set the `TPIDR_EL0` for the target thread,
    /// corresponding to slot 35 in the TCB context.
    ///
    /// # Safety
    ///
    /// The area must be aligned via `align()`, pointing to a exclusive, writable region of at least
    /// `size()` bytes that does not overlap with the template. After initialization, the region is
    /// exclusively owned by the target thread.
    /// The region must remain valid until the target thread stops accessing TLS and must not borrow
    /// stack frames that the creator will subsequently exit.
    /// Initialization writes must be visible to the target thread before it begins using TLS.
    pub const unsafe fn init(&self, area: *mut u8) -> *mut u8 {
        // SAFETY: The caller guarantees the region is valid and disjoint from the template, and the
        // linker guarantees the template length.
        unsafe { self.layout.init(self.data, area) }
    }

    /// Query the TLS region size of the current image, including ABI header, without constructing a
    /// template slice. Has the same [`size`](Self::size) as the layout returned by
    /// [`current`](Self::current). This interface is used by `AArch64` bare metal user images
    /// linked with `moalinker_std`.
    pub fn current_size() -> usize {
        TlsLayout::current().size
    }

    /// Fetch the TLS template layout from the link-time boundary of the current image, without
    /// initializing thread storage. Can be called before TP installation in the first thread, or
    /// provided to creators for preparing new threads with the same image. The template is located
    /// in a static read-only mapping provided by `moalinker_std` and does not depend on the current
    /// thread's TP. This interface is used by `AArch64` bare metal user images.
    pub fn current() -> Self {
        let layout = TlsLayout::current();
        let start = section::tdata_start();
        let data_len = section::tdata_end() - start;
        // SAFETY: Two linkage symbols provide the mapped read-only template range, and the template
        // is entirely within the TLS data region.
        let data = unsafe { slice::from_raw_parts(start as *const u8, data_len) };
        Self { data, layout }
    }
}

#[cfg(test)]
mod tests {
    use moa_sizes::Sizes;

    use super::TlsLayout;

    #[repr(align(64))]
    struct Area([u8; usize::SZ_256]);

    #[test]
    fn aligned_tls_copies_template_and_zeroes_only_its_region() {
        let layout = TlsLayout::new(50, usize::SZ_64);
        assert_eq!(layout.align, usize::SZ_64);
        assert_eq!(layout.size, 114);

        let template = [1, 3, 5, 7];
        let mut first = Area([0xa5; usize::SZ_256]);
        let mut second = Area([0x5a; usize::SZ_256]);
        let first_ptr = first.0.as_mut_ptr();
        let second_ptr = second.0.as_mut_ptr();
        // SAFETY: Both regions are independent, aligned, sufficiently sized, and do not overlap
        // with the template.
        unsafe {
            assert_eq!(layout.init(&template, first_ptr), first_ptr);
            assert_eq!(layout.init(&template, second_ptr), second_ptr);
        }
        assert_eq!(first.0[..64], [0; 64]);
        assert_eq!(first.0[64..68], template);
        assert_eq!(first.0[68..114], [0; 46]);
        assert_eq!(first.0[114..], [0xa5; 142]);
        assert_eq!(second.0[114..], [0x5a; 142]);
        first.0[64] = 99;
        assert_eq!(first.0[64], 99);
        assert_eq!(second.0[64], 1);
    }

    #[test]
    fn empty_tls_keeps_the_aarch64_abi_header() {
        let layout = TlsLayout::new(0, usize::SZ_16);
        assert_eq!(layout.align, usize::SZ_16);
        assert_eq!(layout.size, usize::SZ_16);
    }
}
