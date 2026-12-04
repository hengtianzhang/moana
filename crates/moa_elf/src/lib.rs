// SPDX-License-Identifier: Apache-2.0
//! 静态 `AArch64` ELF64 可执行映像的只读解析器。
//!
//! 从小端 ELF 的文件头与程序头读取入口地址及装载段。解析过程不分配内存，
//! 段数据直接借用输入字节。调用方根据段权限和地址检查实际装载布局，
//! 再复制文件内容并清零内存中的尾部。裁剪节表和符号表后的映像仍可读。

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

/// `PT_LOAD` 程序头，描述需要装载到内存的段。
pub const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const PT_INTERP: u32 = 3;
/// `PT_TLS` 程序头，描述线程本地存储模板。
pub const PT_TLS: u32 = 7;
/// `PT_GNU_STACK` 程序头，记录初始栈的属性。
pub const PT_GNU_STACK: u32 = 0x6474_e551;

/// 映像解析失败的原因。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ElfError {
    /// 文件头或程序头表超出输入范围。
    Truncated,
    /// ELF 文件标识错误。
    BadMagic,
    /// 文件类型、目标架构、字长、字节序或版本不受支持。
    UnsupportedFormat,
    /// 文件头或程序头的尺寸错误，或程序头表起点与文件头重叠。
    BadHeader,
    /// 程序头数量使用需通过节表解析的扩展编码。
    ExtendedProgramHeaderCount,
    /// 映像含动态链接信息或解释器。
    DynamicLinking,
    /// 装载段的文件字节越界、文件长度大于内存长度，或虚拟区间溢出。
    BadLoadRange,
    /// 装载段的对齐值无效，或文件偏移与虚拟地址不满足该对齐值。
    BadLoadAlignment,
    /// 入口地址未按 `AArch64` 指令对齐，或入口指令未包含在可执行装载段的文件内容中。
    BadEntry,
}

bitflags! {
    /// ELF 程序头 `p_flags` 字段。
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub struct SegmentFlags: u32 {
        /// 该段可执行。
        const EXECUTE = 1;
        /// 该段可写。
        const WRITE = 2;
        /// 该段可读。
        const READ = 4;
    }
}

/// 借用 ELF 字节的程序头视图。
#[derive(Clone, Copy, Debug)]
pub struct ProgramHeader<'a> {
    bytes: &'a [u8],
    header: &'a [u8; PROGRAM_HEADER_SIZE],
}

impl<'a> ProgramHeader<'a> {
    /// 段类型 `p_type`，例如 [`PT_LOAD`]。
    pub const fn kind(&self) -> u32 {
        u32::from_le_bytes(field(self.header, 0))
    }

    /// 段权限 `p_flags`，保留 ELF 中的全部位。
    pub const fn flags(&self) -> SegmentFlags {
        SegmentFlags::from(u32::from_le_bytes(field(self.header, 4)))
    }

    /// 段在文件中的起始偏移 `p_offset`。
    pub const fn offset(&self) -> u64 {
        u64::from_le_bytes(field(self.header, 8))
    }

    /// 段的链接虚拟地址 `p_vaddr`。
    pub const fn vaddr(&self) -> u64 {
        u64::from_le_bytes(field(self.header, 16))
    }

    /// ELF 程序头中的物理地址 `p_paddr`。实际装载位置由调用方选择。
    pub const fn paddr(&self) -> u64 {
        u64::from_le_bytes(field(self.header, 24))
    }

    /// 段的文件长度 `p_filesz`。
    pub const fn filesz(&self) -> u64 {
        u64::from_le_bytes(field(self.header, 32))
    }

    /// 段的内存长度 `p_memsz`。
    pub const fn memsz(&self) -> u64 {
        u64::from_le_bytes(field(self.header, 40))
    }

    /// 段的对齐要求 `p_align`。取值为零或一表示无需对齐。
    pub const fn align(&self) -> u64 {
        u64::from_le_bytes(field(self.header, 48))
    }

    /// 段的文件内容。长度为零时返回空切片，其余越界范围返回 `None`。
    /// [`Elf64::load_segments`] 返回的段在解析时已校验此范围。
    pub fn file_data(&self) -> Option<&'a [u8]> {
        if self.filesz() == 0 {
            return Some(&[]);
        }
        let offset = usize::try_from(self.offset()).ok()?;
        let size = usize::try_from(self.filesz()).ok()?;
        self.bytes.get(offset..offset.checked_add(size)?)
    }

    /// 给定虚拟地址处是否有一条完整、对齐且由可执行装载段文件数据提供的指令。
    pub const fn contains_instruction(&self, address: u64) -> bool {
        let Some(end) = address.checked_add(AARCH64_INSTRUCTION_SIZE) else { return false };
        self.kind() == PT_LOAD
            && self.flags().contains(SegmentFlags::EXECUTE)
            && is_aligned(address, AARCH64_INSTRUCTION_SIZE)
            && self.vaddr() <= address
            && end <= self.vaddr() + self.filesz()
    }

    /// 装载段在文件数据之后需要清零的虚拟地址区间。
    /// 文件长度等于内存长度时返回空区间，其他程序头返回 `None`。
    pub const fn zero_fill(&self) -> Option<Range<u64>> {
        if self.kind() != PT_LOAD {
            return None;
        }
        // 解析已校验 PT_LOAD 的内存末端以及文件长度。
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

/// 已校验的静态 `AArch64` ELF64 可执行映像。
#[derive(Clone, Copy, Debug)]
pub struct Elf64<'a> {
    bytes: &'a [u8],
    entry: u64,
    headers: &'a [[u8; PROGRAM_HEADER_SIZE]],
}

impl<'a> Elf64<'a> {
    /// 借用映像字节并校验文件头、程序头表、所有装载段及执行入口。
    ///
    /// 解析开销随程序头数量增长，段内容只检查范围。
    /// 实际物理位置、映射粒度、段间冲突与权限由装载方校验。
    ///
    /// # Errors
    /// 输入截断、格式不受支持，或头部、段范围、段对齐及入口非法时返回 [`ElfError`]。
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
        let table_len =
            usize::from(phnum).checked_mul(PROGRAM_HEADER_SIZE).ok_or(ElfError::Truncated)?;
        let table_end = phoff.checked_add(table_len).ok_or(ElfError::Truncated)?;
        let table = bytes.get(phoff..table_end).ok_or(ElfError::Truncated)?;
        let (headers, _) = table.as_chunks();
        let entry = u64::from_le_bytes(field(header, 24));
        Self::validate_segments(bytes, headers, entry)?;
        Ok(Self { bytes, entry, headers })
    }

    /// 映像的虚拟入口地址。
    pub const fn entry(&self) -> u64 {
        self.entry
    }

    /// 按 ELF 程序头表的顺序遍历所有程序头。
    pub fn program_headers(
        &self,
    ) -> impl ExactSizeIterator<Item = ProgramHeader<'a>> + FusedIterator + Clone + use<'a> {
        let bytes = self.bytes;
        self.headers.iter().map(move |header| ProgramHeader { bytes, header })
    }

    /// 按 ELF 程序头表的顺序遍历内存长度非零的装载段。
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
