// SPDX-License-Identifier: Apache-2.0
//! Boundary tests for the startup image parsing interface.

use moa_elf::{Elf64, ElfError, PT_LOAD, SegmentFlags};

const TEXT_VADDR: u64 = 0xffff_0000_0200_0000;
const BSS_VADDR: u64 = 0xffff_0000_0220_0000;
const TEXT_HEADER: usize = 64;
const BSS_HEADER: usize = 120;
const TEXT_OFFSET: usize = 176;
const ELF_SIZE: usize = TEXT_OFFSET + 4;

fn write(bytes: &mut [u8], offset: usize, value: &[u8]) {
    bytes[offset..offset + value.len()].copy_from_slice(value);
}

fn executable() -> [u8; ELF_SIZE] {
    let mut bytes = [0; ELF_SIZE];
    write(&mut bytes, 0, b"\x7fELF\x02\x01\x01");
    write(&mut bytes, 16, &2u16.to_le_bytes());
    write(&mut bytes, 18, &183u16.to_le_bytes());
    write(&mut bytes, 20, &1u32.to_le_bytes());
    write(&mut bytes, 24, &TEXT_VADDR.to_le_bytes());
    write(&mut bytes, 32, &(TEXT_HEADER as u64).to_le_bytes());
    write(&mut bytes, 52, &64u16.to_le_bytes());
    write(&mut bytes, 54, &56u16.to_le_bytes());
    write(&mut bytes, 56, &2u16.to_le_bytes());

    write(&mut bytes, TEXT_HEADER, &PT_LOAD.to_le_bytes());
    let flags = SegmentFlags::READ | SegmentFlags::EXECUTE;
    write(&mut bytes, TEXT_HEADER + 4, &flags.value().to_le_bytes());
    write(&mut bytes, TEXT_HEADER + 8, &(TEXT_OFFSET as u64).to_le_bytes());
    write(&mut bytes, TEXT_HEADER + 16, &TEXT_VADDR.to_le_bytes());
    write(&mut bytes, TEXT_HEADER + 24, &0x2_0000_0000u64.to_le_bytes());
    write(&mut bytes, TEXT_HEADER + 32, &4u64.to_le_bytes());
    write(&mut bytes, TEXT_HEADER + 40, &8u64.to_le_bytes());
    write(&mut bytes, TEXT_HEADER + 48, &16u64.to_le_bytes());
    write(&mut bytes, TEXT_OFFSET, &0xd503_201fu32.to_le_bytes());

    write(&mut bytes, BSS_HEADER, &PT_LOAD.to_le_bytes());
    let flags = SegmentFlags::READ | SegmentFlags::WRITE;
    write(&mut bytes, BSS_HEADER + 4, &flags.value().to_le_bytes());
    write(&mut bytes, BSS_HEADER + 8, &u64::MAX.to_le_bytes());
    write(&mut bytes, BSS_HEADER + 16, &BSS_VADDR.to_le_bytes());
    write(&mut bytes, BSS_HEADER + 40, &32u64.to_le_bytes());
    bytes
}

#[test]
fn reads_high_virtual_addresses_and_borrows_file_contents() {
    let mut input = [0; ELF_SIZE + 1];
    input[1..].copy_from_slice(&executable());
    let bytes = &input[1..];
    let elf = Elf64::parse(bytes).unwrap();
    assert_eq!(elf.entry(), TEXT_VADDR);
    assert_eq!(elf.program_headers().len(), 2);

    let mut loads = elf.load_segments();
    let text = loads.next().unwrap();
    assert_eq!(text.paddr(), 0x2_0000_0000);
    assert_eq!(text.flags(), SegmentFlags::READ | SegmentFlags::EXECUTE);
    assert_eq!(text.file_data().unwrap().as_ptr(), bytes[TEXT_OFFSET..].as_ptr());
    assert_eq!(text.zero_fill(), Some(TEXT_VADDR + 4..TEXT_VADDR + 8));

    assert!(text.contains_instruction(TEXT_VADDR));
    for address in [TEXT_VADDR + 1, TEXT_VADDR + 4, u64::MAX] {
        assert!(!text.contains_instruction(address));
    }

    let bss = loads.next().unwrap();
    assert!(!bss.contains_instruction(BSS_VADDR));
    assert_eq!(bss.file_data(), Some(&[][..]));
    assert_eq!(bss.zero_fill(), Some(BSS_VADDR..BSS_VADDR + 32));
    assert!(loads.next().is_none());
}

#[test]
fn checks_all_program_headers_before_returning_an_image() {
    let bytes = executable();
    assert_eq!(Elf64::parse(&bytes[..TEXT_OFFSET - 1]).unwrap_err(), ElfError::Truncated);
    assert_eq!(Elf64::parse(&bytes[..ELF_SIZE - 1]).unwrap_err(), ElfError::BadLoadRange);

    for (offset, value, error) in [
        (TEXT_HEADER + 40, 3, ElfError::BadLoadRange),
        (TEXT_HEADER + 48, 3, ElfError::BadLoadAlignment),
        (TEXT_HEADER + 48, 32, ElfError::BadLoadAlignment),
        (BSS_HEADER + 16, u64::MAX, ElfError::BadLoadRange),
        (BSS_HEADER + 32, 1, ElfError::BadLoadRange),
    ] {
        let mut bytes = executable();
        write(&mut bytes, offset, &value.to_le_bytes());
        assert_eq!(Elf64::parse(&bytes).unwrap_err(), error);
    }
}

#[test]
fn rejects_invalid_entry_and_dynamic_program_headers() {
    for entry in [TEXT_VADDR + 1, TEXT_VADDR + 4, BSS_VADDR, u64::MAX] {
        let mut bytes = executable();
        write(&mut bytes, 24, &entry.to_le_bytes());
        assert_eq!(Elf64::parse(&bytes).unwrap_err(), ElfError::BadEntry);
    }

    for kind in [2u32, 3] {
        let mut bytes = executable();
        write(&mut bytes, BSS_HEADER, &kind.to_le_bytes());
        assert_eq!(Elf64::parse(&bytes).unwrap_err(), ElfError::DynamicLinking);
    }
}

#[test]
fn rejects_unusable_file_headers() {
    for (offset, value, error) in [
        (16, 3u16, ElfError::UnsupportedFormat),
        (18, 62, ElfError::UnsupportedFormat),
        (20, 0, ElfError::UnsupportedFormat),
        (52, 0, ElfError::BadHeader),
        (54, 0, ElfError::BadHeader),
        (56, u16::MAX, ElfError::ExtendedProgramHeaderCount),
    ] {
        let mut bytes = executable();
        write(&mut bytes, offset, &value.to_le_bytes());
        assert_eq!(Elf64::parse(&bytes).unwrap_err(), error);
    }
}
