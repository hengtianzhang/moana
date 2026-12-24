//! Verify the image's load layout and copy ELF load segments.

use core::ops::Range;
use core::ptr;

use moa_align::{align_down, align_up, is_aligned};
use moa_boot::{
    ImageRegion, KERNEL_LINK_BASE, KERNEL_RESUME_FIELD, PAGE_SIZE, RootTaskImage, RootTaskStack,
};
use moa_elf::{Elf64, PT_GNU_STACK, ProgramHeader, SegmentFlags};
use moa_uapi::PhysAddr;

const READ: u32 = SegmentFlags::READ.value();
const READ_EXECUTE: u32 = SegmentFlags::READ.union(SegmentFlags::EXECUTE).value();
const READ_WRITE: u32 = SegmentFlags::READ.union(SegmentFlags::WRITE).value();

pub(super) fn kernel_end(elf: &Elf64<'_>) -> u64 {
    let mut end = KERNEL_LINK_BASE;
    for segment in elf.load_segments() {
        assert!(segment.vaddr() >= end, "kernel PT_LOAD ranges overlap or precede the link base");
        end = segment.vaddr() + segment.memsz();
    }
    end
}

/// Read the link offset from the cold boot section. The entry point must be located within the file
/// data of a subsequent resident executable section.
pub(super) fn resume_offset(elf: &Elf64<'_>) -> u64 {
    let mut segments = elf.load_segments();
    let head = segments.next().expect("missing kernel entry segment");
    assert_eq!(head.vaddr(), KERNEL_LINK_BASE, "invalid kernel header address");
    assert!(head.flags().contains(SegmentFlags::EXECUTE), "kernel header must be executable");
    let data = head.file_data().expect("missing kernel header");
    let field = data
        .get(KERNEL_RESUME_FIELD..KERNEL_RESUME_FIELD + size_of::<u64>())
        .expect("missing kernel resume offset");
    let offset = u64::from_le_bytes(field.try_into().unwrap());
    let entry = KERNEL_LINK_BASE.checked_add(offset).expect("kernel resume address wraps");
    assert!(
        segments.any(|segment| segment.contains_instruction(entry)),
        "kernel resume entry outside resident executable segment"
    );
    offset
}

fn root_stack(elf: &Elf64<'_>, limit: u64) -> RootTaskStack {
    let mut headers = elf.program_headers().filter(|header| header.kind() == PT_GNU_STACK);
    let header = headers.next().expect("missing root task PT_GNU_STACK");
    assert!(headers.next().is_none(), "duplicate root task PT_GNU_STACK");
    let base = header.vaddr();
    let top = base.checked_add(header.memsz()).expect("root task stack wraps");
    assert!(
        top == limit && base < top && is_aligned(base, PAGE_SIZE),
        "invalid root task stack range"
    );
    assert_eq!(header.filesz(), 0, "root task stack must not contain file data");
    let flags = header.flags();
    assert!(flags.contains(SegmentFlags::READ | SegmentFlags::WRITE), "root task stack needs RW");
    RootTaskStack { base, top, flags }
}

/// Return the range of pages that need to be loaded, and the user stack
/// pages provided by the kernel.
pub(super) fn root_layout(elf: &Elf64<'_>, limit: u64) -> (Range<u64>, RootTaskStack) {
    let stack = root_stack(elf, limit);
    let mut start = u64::MAX;
    let mut end = 0;
    let mut permissions = 0;
    for segment in elf.load_segments() {
        let region = root_pages(&segment);
        assert!(region.start >= end, "root task PT_LOAD pages overlap or are unordered");
        start = start.min(region.start);
        end = region.end;

        let flags = segment.flags().value() & SegmentFlags::all().value();
        assert!(
            matches!(flags, READ | READ_EXECUTE | READ_WRITE),
            "unsupported root task PT_LOAD permissions"
        );
        assert_eq!(permissions & (1 << flags), 0, "root task PT_LOAD permission appears twice");
        permissions |= 1 << flags;
    }
    assert!(end <= stack.base, "root task PT_LOAD exceeds the start of the user stack");
    (start..end, stack)
}

/// Load each segment of the first user task into the physical address range by directly updating
/// the segment records in the page handoff table.
/// # Safety
///
/// Virtual and physical base addresses must be page-aligned. The target page must be
/// identity-mapped, writable, exclusive, and distinct from both the source
/// mapping and the handoff page.
pub(super) unsafe fn load_root(
    elf: &Elf64<'_>,
    virtual_base: u64,
    physical_base: u64,
    image: &mut RootTaskImage,
) {
    for segment in elf.load_segments() {
        let paddr = physical_base + (segment.vaddr() - virtual_base);
        let end = paddr + segment.memsz();
        let page_start = align_down(paddr, PAGE_SIZE) as *mut u8;
        let page_end = align_up(end, PAGE_SIZE) as *mut u8;
        let start = paddr as *mut u8;
        let end = end as *mut u8;
        // SAFETY: The caller guarantees that the entire page range is writable and does not overlap
        // with any other mapping.
        unsafe {
            ptr::write_bytes(page_start, 0, start.addr() - page_start.addr());
            load_segment(&segment, paddr);
            ptr::write_bytes(end, 0, page_end.addr() - end.addr());
        }
        let region = ImageRegion {
            paddr: PhysAddr::from(paddr),
            vaddr: segment.vaddr(),
            len: segment.memsz(),
        };
        match segment.flags().value() & SegmentFlags::all().value() {
            READ => image.rodata = region,
            READ_EXECUTE => image.text = region,
            READ_WRITE => {
                let filesz = segment.filesz();
                image.data = ImageRegion { len: filesz, ..region };
                image.bss = ImageRegion {
                    paddr: PhysAddr::from(paddr + filesz),
                    vaddr: region.vaddr + filesz,
                    len: region.len - filesz,
                };
            },
            _ => unreachable!("root task segment has been validated"),
        }
    }
}

/// Copy the verified loaded segment and zero out the memory following the file content.
/// # Safety
///
/// The segment must cover the entire memory range starting at `paddr` and must be writable, without
/// overlapping the segment's file data.
pub(super) unsafe fn load_segment(segment: &ProgramHeader<'_>, paddr: u64) {
    let bytes = segment.file_data().expect("validated PT_LOAD data");
    let zero_len =
        usize::try_from(segment.memsz() - segment.filesz()).expect("PT_LOAD zero fill length");
    let dest = paddr as *mut u8;
    // SAFETY: The caller has checked the segment length and guarantees exclusive write access to a
    // destination range disjoint from the source.
    unsafe {
        ptr::copy_nonoverlapping(bytes.as_ptr(), dest, bytes.len());
        ptr::write_bytes(dest.add(bytes.len()), 0, zero_len);
    }
}

fn root_pages(segment: &ProgramHeader<'_>) -> Range<u64> {
    let start = align_down(segment.vaddr(), PAGE_SIZE);
    let end = segment.vaddr() + segment.memsz();
    assert!(end <= u64::MAX - (PAGE_SIZE - 1), "root task PT_LOAD page range wraps");
    start..align_up(end, PAGE_SIZE)
}
