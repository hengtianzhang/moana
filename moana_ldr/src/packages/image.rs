//! 校验映像的装载布局并复制 ELF 装载段。

use core::ops::Range;
use core::ptr;

use moa_align::{align_down, align_up, is_aligned};
use moa_boot::{ImageRegion, KERNEL_LINK_BASE, KERNEL_RESUME_FIELD, RootTaskImage, RootTaskStack};
use moa_elf::{Elf64, PT_GNU_STACK, ProgramHeader, SegmentFlags};
use moa_uapi::PhysAddr;

use crate::mmap::PAGE_SIZE;

const READ: u32 = SegmentFlags::READ.value();
const READ_EXECUTE: u32 = SegmentFlags::READ.union(SegmentFlags::EXECUTE).value();
const READ_WRITE: u32 = SegmentFlags::READ.union(SegmentFlags::WRITE).value();

pub(super) fn kernel_end(elf: Elf64<'_>) -> u64 {
    let mut end = KERNEL_LINK_BASE;
    for segment in elf.load_segments() {
        assert!(segment.vaddr() >= end, "kernel PT_LOAD ranges overlap or precede the link base");
        end = segment.vaddr() + segment.memsz();
    }
    end
}

/// 从冷启动段读取链接偏移，恢复入口必须位于后续常驻可执行段的文件数据中。
pub(super) fn resume_offset(elf: Elf64<'_>) -> u64 {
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

fn root_stack(elf: Elf64<'_>, limit: u64) -> RootTaskStack {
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

/// 返回需要装载的页范围，以及由内核提供物理页的用户栈。
pub(super) fn root_layout(elf: Elf64<'_>, limit: u64) -> (Range<u64>, RootTaskStack) {
    let stack = root_stack(elf, limit);
    let mut start = u64::MAX;
    let mut end = 0;
    let mut permissions = 0;
    for segment in elf.load_segments() {
        let region = root_pages(segment);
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

const EMPTY_REGION: ImageRegion = ImageRegion { paddr: PhysAddr::from(0), vaddr: 0, len: 0 };

/// 将首个用户任务的各段装入已经验证的物理区间。
/// # Safety
/// 调用方须保证目标范围恒等映射、可写、独占，并与源映像分开。
pub(super) unsafe fn load_root(
    elf: Elf64<'_>,
    virtual_base: u64,
    physical_base: u64,
    stack: RootTaskStack,
) -> RootTaskImage {
    let mut image = RootTaskImage {
        entry: elf.entry(),
        text: EMPTY_REGION,
        rodata: EMPTY_REGION,
        data: EMPTY_REGION,
        bss: EMPTY_REGION,
        stack,
    };
    for segment in elf.load_segments() {
        let pages = root_pages(segment);
        let paddr = physical_base + (segment.vaddr() - virtual_base);
        let before = segment.vaddr() - pages.start;
        let after = pages.end - (segment.vaddr() + segment.memsz());
        let leading = usize::try_from(before).expect("root task leading page padding");
        let trailing = usize::try_from(after).expect("root task trailing page padding");
        // SAFETY: 调用方保证完整的页范围可写且不与任何其他映像重叠。
        unsafe {
            ptr::write_bytes((paddr - before) as *mut u8, 0, leading);
            load_segment(segment, paddr);
            ptr::write_bytes((paddr + segment.memsz()) as *mut u8, 0, trailing);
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
    image
}

/// 复制已校验的装载段，并清零文件内容之后的内存。
/// # Safety
/// 段在 `paddr` 起始的整个内存范围须可写，且不与段文件数据重叠。
pub(super) unsafe fn load_segment(segment: ProgramHeader<'_>, paddr: u64) {
    let bytes = segment.file_data().expect("validated PT_LOAD data");
    let zero_len =
        usize::try_from(segment.memsz() - segment.filesz()).expect("PT_LOAD zero fill length");
    let dest = paddr as *mut u8;
    // SAFETY: 调用方保证目标区间独占、可写，与源不重叠，段长已经校验。
    unsafe {
        ptr::copy_nonoverlapping(bytes.as_ptr(), dest, bytes.len());
        ptr::write_bytes(dest.add(bytes.len()), 0, zero_len);
    }
}

fn root_pages(segment: ProgramHeader<'_>) -> Range<u64> {
    let start = align_down(segment.vaddr(), PAGE_SIZE);
    let end = segment.vaddr() + segment.memsz();
    assert!(end <= u64::MAX - (PAGE_SIZE - 1), "root task PT_LOAD page range wraps");
    start..align_up(end, PAGE_SIZE)
}
