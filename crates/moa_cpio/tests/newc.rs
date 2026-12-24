//! Verify ordinary files, directories, symbolic links, and exceptional
//! archives via public interfaces.

use moa_align::align_up;
use moa_cpio::{CpioArchive, CpioError};

const FILE_MODE: u32 = 0o100644;
const DIRECTORY_MODE: u32 = 0o040755;
const SYMLINK_MODE: u32 = 0o120777;

fn append_record(bytes: &mut Vec<u8>, mode: u32, name: &[u8], data: &[u8]) -> (usize, usize) {
    let filesize = u32::try_from(data.len()).unwrap();
    let namesize = u32::try_from(name.len()).unwrap();
    bytes.extend_from_slice(b"070701");
    for field in [1, mode, 0, 0, 1, 0, filesize, 0, 0, 0, 0, namesize, 0] {
        bytes.extend_from_slice(format!("{field:08X}").as_bytes());
    }
    let name_start = bytes.len();
    bytes.extend_from_slice(name);
    bytes.resize(align_up(bytes.len(), 4), 0);
    let data_start = bytes.len();
    bytes.extend_from_slice(data);
    bytes.resize(align_up(bytes.len(), 4), 0);
    (name_start, data_start)
}

fn assert_entry_error(bytes: &[u8], expected: CpioError) {
    let mut entries = CpioArchive::new(bytes).entries();
    assert_eq!(entries.next().unwrap().unwrap_err(), expected);
    assert!(entries.next().is_none());
    assert!(entries.next().is_none());
}

#[test]
fn borrows_file_and_symbolic_links() {
    let mut bytes = Vec::new();
    append_record(&mut bytes, DIRECTORY_MODE, b"elf\0", b"");
    let (name_start, data_start) =
        append_record(&mut bytes, FILE_MODE, b"elf/root-a\0", b"\x7fELF");
    let (_, target_start) =
        append_record(&mut bytes, SYMLINK_MODE, b"root_task/cpu0\0", b"../elf/root-a");
    append_record(&mut bytes, SYMLINK_MODE, b"root_task/cpu2\0", b"../elf/root-a");
    append_record(&mut bytes, 0, b"TRAILER!!!\0\0", b"");
    bytes.extend_from_slice(b"trailing bytes");

    let mut entries = CpioArchive::new(&bytes).entries();
    let directory = entries.next().unwrap().unwrap();
    assert!(directory.is_dir());
    assert_eq!(directory.name, b"elf");
    assert_eq!(directory.symlink_target(), None);

    let file = entries.next().unwrap().unwrap();
    assert!(file.is_file());
    assert_eq!(file.perms(), 0o644);
    assert_eq!(file.name, b"elf/root-a");
    assert_eq!(file.data, b"\x7fELF");
    assert_eq!(file.name.as_ptr(), bytes[name_start..].as_ptr());
    assert_eq!(file.data.as_ptr(), bytes[data_start..].as_ptr());

    let first = entries.next().unwrap().unwrap();
    assert!(first.is_symlink());
    assert_eq!(first.name, b"root_task/cpu0");
    let target = first.symlink_target().unwrap();
    assert_eq!(target, b"../elf/root-a");
    assert_eq!(target.as_ptr(), bytes[target_start..].as_ptr());
    let second = entries.next().unwrap().unwrap();
    assert_eq!(second.name, b"root_task/cpu2");
    assert_eq!(second.symlink_target(), Some(target));
    assert!(entries.next().is_none());
    assert!(entries.next().is_none());
}

#[test]
fn reads_nul_padded_byte_names_from_an_unaligned_archive() {
    for padding in 1..=8 {
        let mut archive = Vec::new();
        let mut name = b"root-\xff".to_vec();
        name.resize(name.len() + padding, 0);
        append_record(&mut archive, FILE_MODE, &name, b"first");
        append_record(&mut archive, FILE_MODE, b"next\0", b"second");
        append_record(&mut archive, 0, b"TRAILER!!!\0", b"");

        let mut prefixed = vec![0];
        prefixed.extend_from_slice(&archive);
        let mut entries = CpioArchive::new(&prefixed[1..]).entries();
        let first = entries.next().unwrap().unwrap();
        assert_eq!(first.name, b"root-\xff");
        assert_eq!(first.data, b"first");
        assert_eq!(entries.next().unwrap().unwrap().data, b"second");
        assert!(entries.next().is_none());
    }
}

#[test]
fn rejects_every_truncated_prefix() {
    let mut bytes = Vec::new();
    append_record(&mut bytes, FILE_MODE, b"root\0", b"ELF");
    append_record(&mut bytes, 0, b"TRAILER!!!\0", b"");

    for end in 0..bytes.len() {
        let mut entries = CpioArchive::new(&bytes[..end]).entries();
        assert_eq!(entries.find_map(Result::err), Some(CpioError::Truncated), "offset {end}");
        assert!(entries.next().is_none());
    }
}

#[test]
fn rejects_invalid_names_and_header_fields() {
    for name in [b"".as_slice(), b"\0", b"root", b"root\0next\0"] {
        let mut bytes = Vec::new();
        append_record(&mut bytes, FILE_MODE, name, b"");
        assert_entry_error(&bytes, CpioError::BadName);
    }

    let mut bytes = Vec::new();
    append_record(&mut bytes, FILE_MODE, b"root\0", b"");
    for (offset, replacement, error) in [
        (5, b'2', CpioError::BadMagic),
        (62, b'X', CpioError::BadHexField),
        (109, b'1', CpioError::BadChecksum),
    ] {
        let mut invalid = bytes.clone();
        invalid[offset] = replacement;
        assert_entry_error(&invalid, error);
    }
}

#[test]
fn rejects_trailer_with_data() {
    let mut bytes = Vec::new();
    append_record(&mut bytes, 0, b"TRAILER!!!\0", b"invalid");
    assert_entry_error(&bytes, CpioError::BadTrailer);
}
