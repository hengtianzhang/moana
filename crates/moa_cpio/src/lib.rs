// SPDX-License-Identifier: Apache-2.0
//! Zero-copy CPIO `newc` archive reader.
//!
//! Read the archived data with filename and content directly borrowed from input bytes, ending with
//! `TRAILER!!!`, from archive `070701`.
//! Validate headers, filenames, and boundaries during iteration, skip file content by length. Link
//! target is resolved by the caller.

#![no_std]

use core::iter::FusedIterator;

use moa_align::align_up;

const NEWC_MAGIC: &[u8; 6] = b"070701";
const TRAILER: &[u8] = b"TRAILER!!!";
const HEX_FIELD_SIZE: usize = 8;
const FIELD_COUNT: usize = 13;
const HEADER_SIZE: usize = NEWC_MAGIC.len() + FIELD_COUNT * HEX_FIELD_SIZE;
const ENTRY_ALIGNMENT: usize = 4;

const S_IFMT: u32 = 0o170000;
const S_IFREG: u32 = 0o100000;
const S_IFDIR: u32 = 0o040000;
const S_IFLNK: u32 = 0o120000;

/// Archive the reason for parse failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CpioError {
    /// Header, filename, data, or alignment padding exceeds input.
    Truncated,
    /// Header ID is not `070701`.
    BadMagic,
    /// The header field contains invalid hexadecimal characters.
    BadHexField,
    /// Filename is empty, or the NUL terminator and padding in the name field are invalid.
    BadName,
    /// The checksum field in `newc` is non-zero.
    BadChecksum,
    /// `TRAILER!!!` Entry contains data.
    BadTrailer,
}

/// A file entry in the archive. The filename and content directly borrow bytes from the archive.
#[derive(Clone, Copy, Debug)]
pub struct CpioEntry<'a> {
    /// Raw filename bytes excluding the terminating NUL and padding.
    pub name: &'a [u8],
    /// Inode number in `c_ino`.
    pub ino: u32,
    /// File type and permission bits in `c_mode`.
    pub mode: u32,
    /// User ID in `c_uid`.
    pub uid: u32,
    /// Group ID in `c_gid`.
    pub gid: u32,
    /// The number of hard links in the `c_nlink` capability.
    pub nlink: u32,
    /// The modification time in `c_mtime`, expressed in Unix timestamp seconds.
    pub mtime: u32,
    /// Entry data, length equal to `c_filesize`.
    pub data: &'a [u8],
}

impl<'a> CpioEntry<'a> {
    /// Return the file type bit from `c_mode`.
    pub const fn file_type(&self) -> u32 {
        self.mode & S_IFMT
    }

    /// Return the permission bits from `c_mode`, including special permission bits.
    pub const fn perms(&self) -> u32 {
        self.mode & 0o7777
    }

    /// Is the entry a regular file?
    pub const fn is_file(&self) -> bool {
        self.file_type() == S_IFREG
    }

    /// Whether the entry is a directory.
    pub const fn is_dir(&self) -> bool {
        self.file_type() == S_IFDIR
    }

    /// Is the entry a symbolic link.
    pub const fn is_symlink(&self) -> bool {
        self.file_type() == S_IFLNK
    }

    /// Returns the byte slice of the target of a symbolic link. Other entry types return `None`.
    pub const fn symlink_target(&self) -> Option<&'a [u8]> {
        if self.is_symlink() { Some(self.data) } else { None }
    }
}

/// Iterator to read entries in archive order.
#[derive(Debug)]
pub struct CpioIter<'a> {
    remaining: Option<&'a [u8]>,
}

impl<'a> Iterator for CpioIter<'a> {
    type Item = Result<CpioEntry<'a>, CpioError>;

    fn next(&mut self) -> Option<Self::Item> {
        match parse_entry(self.remaining.take()?) {
            Ok(Some((entry, remaining))) => {
                self.remaining = Some(remaining);
                Some(Ok(entry))
            },
            Ok(None) => None,
            Err(error) => Some(Err(error)),
        }
    }
}

impl FusedIterator for CpioIter<'_> {}

/// A borrowed read-only view of an archived byte.
#[derive(Clone, Copy, Debug)]
pub struct CpioArchive<'a> {
    bytes: &'a [u8],
}

impl<'a> CpioArchive<'a> {
    /// Borrowing input bytes to parse entries during iteration.
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    /// Iterate until the first `TRAILER!!!`. On encountering a formatting
    /// error, emit one error and halt.
    pub const fn entries(&self) -> CpioIter<'a> {
        CpioIter { remaining: Some(self.bytes) }
    }
}

fn parse_entry(bytes: &[u8]) -> Result<Option<(CpioEntry<'_>, &[u8])>, CpioError> {
    let header = bytes.get(..HEADER_SIZE).ok_or(CpioError::Truncated)?;
    let fields_bytes = header.strip_prefix(NEWC_MAGIC).ok_or(CpioError::BadMagic)?;
    let mut fields = [0; FIELD_COUNT];
    let (encoded_fields, _) = fields_bytes.as_chunks::<HEX_FIELD_SIZE>();
    for (field, encoded) in fields.iter_mut().zip(encoded_fields) {
        *field = parse_hex(encoded)?;
    }
    let [ino, mode, uid, gid, nlink, mtime, filesize, _, _, _, _, namesize, check] = fields;
    if check != 0 {
        return Err(CpioError::BadChecksum);
    }

    let namesize = usize::try_from(namesize).map_err(|_| CpioError::Truncated)?;
    let name_end = HEADER_SIZE.checked_add(namesize).ok_or(CpioError::Truncated)?;
    let name_field = bytes.get(HEADER_SIZE..name_end).ok_or(CpioError::Truncated)?;
    let terminator = name_field.iter().position(|&byte| byte == 0).ok_or(CpioError::BadName)?;
    let (name, padding) = name_field.split_at(terminator);
    if name.is_empty() || padding.iter().any(|&byte| byte != 0) {
        return Err(CpioError::BadName);
    }

    // Before aligning, verify that the endpoint lies within the slice, ensuring the
    // addition does not overflow.
    let data_start = align_up(name_end, ENTRY_ALIGNMENT);
    let filesize = usize::try_from(filesize).map_err(|_| CpioError::Truncated)?;
    let data_end = data_start.checked_add(filesize).ok_or(CpioError::Truncated)?;
    let data = bytes.get(data_start..data_end).ok_or(CpioError::Truncated)?;
    let remaining = bytes.get(align_up(data_end, ENTRY_ALIGNMENT)..).ok_or(CpioError::Truncated)?;

    if name == TRAILER {
        return if data.is_empty() { Ok(None) } else { Err(CpioError::BadTrailer) };
    }

    Ok(Some((CpioEntry { name, ino, mode, uid, gid, nlink, mtime, data }, remaining)))
}

fn parse_hex(bytes: &[u8]) -> Result<u32, CpioError> {
    let mut value = 0;
    for &byte in bytes {
        let digit = match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            b'A'..=b'F' => byte - b'A' + 10,
            _ => return Err(CpioError::BadHexField),
        };
        value = (value << 4) | u32::from(digit);
    }
    Ok(value)
}
