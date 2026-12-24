// SPDX-License-Identifier: Apache-2.0
//! Read-only parser for static `AArch64` ELF64 executable images.
//!
//! Read entry address and load segment information from the little-endian ELF file header and
//! program header. The parsing process does not allocate memory. Segment data is directly borrowed
//! from input bytes. The caller verifies the actual load layout based on segment permissions and
//! addresses, then copies the file content and zeros the trailing memory. The image, after pruning
//! section and symbol tables, remains readable.

#![no_std]
#![feature(const_trait_impl)]

use core::iter::FusedIterator;
use core::ops::Range;

use moa_align::is_aligned;
use moa_bitflags::bitflags;

const HEADER_SIZE: usize = 64;
const PROGRAM_HEADER_SIZE: usize = 56;
const ELF_MAGIC: &[u8; 4] = b"\x7fELF";
const ELFCLASS64: u8 = 2;
const ELFDATA2LSB: u8 = 1;
const EV_CURRENT: u8 = 1;
const ET_EXEC: u16 = 2;
const EM_AARCH64: u16 = 183;
const PN_XNUM: u16 = u16::MAX;
const AARCH64_INSTRUCTION_SIZE: u64 = 4;

/// `PT_LOAD` program header describes segments that need to be loaded into memory.
pub const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const PT_INTERP: u32 = 3;
/// `PT_TLS` program header describes a thread-local storage template.
pub const PT_TLS: u32 = 7;
/// `PT_GNU_STACK` program header, records attributes of the initial stack.
pub const PT_GNU_STACK: u32 = 0x6474_e551;

/// Reason for image parsing failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ElfError {
    /// Header or program header table out of input range.
    Truncated,
    /// ELF file header error.
    BadMagic,
    /// File type, target architecture, word size, byte order, or version not supported.
    UnsupportedFormat,
    /// Incorrect size for the file header or program header, or the program header table start
    /// overlaps with the file header.
    BadHeader,
    /// The number of program headers must be determined using extended encoding
    /// resolved via section table.
    ExtendedProgramHeaderCount,
    /// Image contains dynamic linking information or an interpreter.
    DynamicLinking,
    /// File byte overflow in load segment, file length greater than memory length, or virtual
    /// address overflow.
    BadLoadRange,
    /// Invalid alignment value for the load segment, or the file offset does not satisfy the
    /// alignment requirement of the virtual address.
    BadLoadAlignment,
    /// Entry address is not aligned to `AArch64` instruction boundaries, or the entry instruction
    /// is not present in the file content of an executable load segment.
    BadEntry,
}

bitflags! {
    /// ELF program header `p_flags` field.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub struct SegmentFlags: u32 {
        /// This segment is executable.
        const EXECUTE = 1;
        /// This region is writable.
        const WRITE = 2;
        /// This section is readable.
        const READ = 4;
    }
}

/// Borrow a program header view of the ELF bytes.
#[derive(Clone, Copy, Debug)]
pub struct ProgramHeader<'a> {
    bytes: &'a [u8],
    header: &'a [u8; PROGRAM_HEADER_SIZE],
}

impl<'a> ProgramHeader<'a> {
    /// Section type `p_type`, for example [`PT_LOAD`].
    pub const fn kind(&self) -> u32 {
        u32::from_le_bytes(field(self.header, 0))
    }

    /// Page permission `p_flags` retains all bits from ELF.
    pub const fn flags(&self) -> SegmentFlags {
        SegmentFlags::from(u32::from_le_bytes(field(self.header, 4)))
    }

    /// Section's starting offset within the file `p_offset`.
    pub const fn offset(&self) -> u64 {
        u64::from_le_bytes(field(self.header, 8))
    }

    /// The virtual address `p_vaddr` of the segment's link.
    pub const fn vaddr(&self) -> u64 {
        u64::from_le_bytes(field(self.header, 16))
    }

    /// Physical address `p_paddr` in ELF program headers. The actual load
    /// position is chosen by the caller.
    pub const fn paddr(&self) -> u64 {
        u64::from_le_bytes(field(self.header, 24))
    }

    /// The file length of the segment `p_filesz`.
    pub const fn filesz(&self) -> u64 {
        u64::from_le_bytes(field(self.header, 32))
    }

    /// The memory length of the segment `p_memsz`.
    pub const fn memsz(&self) -> u64 {
        u64::from_le_bytes(field(self.header, 40))
    }

    /// Section alignment requirement `p_align`. A value of zero or one indicates no alignment.
    pub const fn align(&self) -> u64 {
        u64::from_le_bytes(field(self.header, 48))
    }

    /// The file content of a segment. Returns an empty slice when the length is zero, otherwise
    /// returns `None` for out-of-bounds ranges. The segments returned by [`Elf64::load_segments`]
    /// have had this range validated during parsing.
    pub fn file_data(&self) -> Option<&'a [u8]> {
        if self.filesz() == 0 {
            return Some(&[]);
        }
        let offset = usize::try_from(self.offset()).ok()?;
        let size = usize::try_from(self.filesz()).ok()?;
        self.bytes.get(offset..offset.checked_add(size)?)
    }

    /// Does a complete, aligned instruction exist at the given virtual address, provided by
    /// executable load segment file data?
    pub const fn contains_instruction(&self, address: u64) -> bool {
        let Some(end) = address.checked_add(AARCH64_INSTRUCTION_SIZE) else { return false };
        self.kind() == PT_LOAD
            && self.flags().contains(SegmentFlags::EXECUTE)
            && is_aligned(address, AARCH64_INSTRUCTION_SIZE)
            && self.vaddr() <= address
            && end <= self.vaddr() + self.filesz()
    }

    /// The zeroing virtual address range required for the load segment after file data.
    /// Returns an empty interval when the file length equals the memory length. For all other
    /// program headers, returns `None`.
    pub const fn zero_fill(&self) -> Option<Range<u64>> {
        if self.kind() != PT_LOAD {
            return None;
        }
        // Parse the end of memory for a validated PT_LOAD segment and the file length.
        Some(self.vaddr() + self.filesz()..self.vaddr() + self.memsz())
    }

    fn validate_load(&self) -> Result<(), ElfError> {
        if self.filesz() > self.memsz()
            || self.vaddr().checked_add(self.memsz()).is_none()
            || self.file_data().is_none()
        {
            return Err(ElfError::BadLoadRange);
        }
        let align = self.align();
        if align > 1
            && (!align.is_power_of_two()
                || !is_aligned(self.vaddr().wrapping_sub(self.offset()), align))
        {
            return Err(ElfError::BadLoadAlignment);
        }
        Ok(())
    }
}

/// Validated static `AArch64` ELF64 executable image.
#[derive(Clone, Copy, Debug)]
pub struct Elf64<'a> {
    bytes: &'a [u8],
    entry: u64,
    headers: &'a [[u8; PROGRAM_HEADER_SIZE]],
}

impl<'a> Elf64<'a> {
    /// Borrow image bytes and verify the file header, program header table, all load segments, and
    /// execution entry point.
    ///
    /// Overhead of parsing scales with the number of program headers. Segment content is checked
    /// only for range. Actual physical locations, mapping granularity, segment conflicts, and
    /// permissions are validated by the loader.
    ///
    /// # Errors
    ///
    /// Returns [`ElfError`] when input is truncated, format is not supported, or header, section
    /// ranges, section alignment, or entry point is invalid.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, ElfError> {
        let header = bytes.first_chunk::<HEADER_SIZE>().ok_or(ElfError::Truncated)?;
        if !header.starts_with(ELF_MAGIC) {
            return Err(ElfError::BadMagic);
        }
        if header[4] != ELFCLASS64
            || header[5] != ELFDATA2LSB
            || header[6] != EV_CURRENT
            || u16::from_le_bytes(field(header, 16)) != ET_EXEC
            || u16::from_le_bytes(field(header, 18)) != EM_AARCH64
            || u32::from_le_bytes(field(header, 20)) != u32::from(EV_CURRENT)
        {
            return Err(ElfError::UnsupportedFormat);
        }

        let phoff = usize::try_from(u64::from_le_bytes(field(header, 32)))
            .map_err(|_| ElfError::Truncated)?;
        let ehsize = usize::from(u16::from_le_bytes(field(header, 52)));
        let phentsize = usize::from(u16::from_le_bytes(field(header, 54)));
        let phnum = u16::from_le_bytes(field(header, 56));
        if phnum == PN_XNUM {
            return Err(ElfError::ExtendedProgramHeaderCount);
        }
        if phnum == 0 || ehsize != HEADER_SIZE || phentsize != PROGRAM_HEADER_SIZE || phoff < ehsize
        {
            return Err(ElfError::BadHeader);
        }
        let table_len = usize::from(phnum) * PROGRAM_HEADER_SIZE;
        let table_end = phoff.checked_add(table_len).ok_or(ElfError::Truncated)?;
        let table = bytes.get(phoff..table_end).ok_or(ElfError::Truncated)?;
        let (headers, _) = table.as_chunks();
        let entry = u64::from_le_bytes(field(header, 24));
        Self::validate_segments(bytes, headers, entry)?;
        Ok(Self { bytes, entry, headers })
    }

    /// Virtual entry address of the image.
    pub const fn entry(&self) -> u64 {
        self.entry
    }

    /// Iterate over all program headers in the order specified by the ELF program header table.
    pub fn program_headers(
        &self,
    ) -> impl ExactSizeIterator<Item = ProgramHeader<'a>> + FusedIterator + Clone + use<'a> {
        let bytes = self.bytes;
        self.headers.iter().map(move |header| ProgramHeader { bytes, header })
    }

    /// Iterate over memory segments with non-zero length in the order specified by the
    /// ELF program header table.
    pub fn load_segments(&self) -> impl FusedIterator<Item = ProgramHeader<'a>> + Clone + use<'a> {
        self.program_headers().filter(|header| header.kind() == PT_LOAD && header.memsz() != 0)
    }

    fn validate_segments(
        bytes: &[u8],
        headers: &[[u8; PROGRAM_HEADER_SIZE]],
        entry: u64,
    ) -> Result<(), ElfError> {
        let mut has_entry = false;
        for raw in headers {
            let header = ProgramHeader { bytes, header: raw };
            match header.kind() {
                PT_LOAD => {
                    header.validate_load()?;
                    has_entry |= header.contains_instruction(entry);
                },
                PT_DYNAMIC | PT_INTERP => return Err(ElfError::DynamicLinking),
                _ => {},
            }
        }
        if !has_entry {
            return Err(ElfError::BadEntry);
        }
        Ok(())
    }
}

const fn field<const N: usize>(bytes: &[u8], offset: usize) -> [u8; N] {
    *bytes.split_at(offset).1.first_chunk().expect("ELF field is part of a fixed-size header")
}
