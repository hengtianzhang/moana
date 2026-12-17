// SPDX-License-Identifier: Apache-2.0
//! 零拷贝的 CPIO `newc` 归档读取器。
//!
//! 读取以 `TRAILER!!!` 结束的 `070701` 归档，文件名和内容直接借用输入字节。
//! 迭代时校验头部、文件名和边界，按长度跳过文件内容。链接目标由调用方解析。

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

/// 归档解析失败的原因。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CpioError {
    /// 头部、文件名、数据或对齐填充超出输入。
    Truncated,
    /// 头部标识不是 `070701`。
    BadMagic,
    /// 头部字段含有无效的十六进制字符。
    BadHexField,
    /// 文件名为空，或名称字段的 NUL 终止符及填充无效。
    BadName,
    /// `newc` 头部的校验和字段非零。
    BadChecksum,
    /// `TRAILER!!!` 条目含有数据。
    BadTrailer,
}

/// 归档里的一条文件记录。文件名和内容直接借用归档字节。
#[derive(Clone, Copy, Debug)]
pub struct CpioEntry<'a> {
    /// 文件名的原始字节，不含末尾的 NUL 及其填充。
    pub name: &'a [u8],
    /// `c_ino` 中的 inode 号。
    pub ino: u32,
    /// `c_mode` 中的文件类型和权限位。
    pub mode: u32,
    /// `c_uid` 中的用户 ID。
    pub uid: u32,
    /// `c_gid` 中的组 ID。
    pub gid: u32,
    /// `c_nlink` 中的硬链接数。
    pub nlink: u32,
    /// `c_mtime` 中的修改时间，以 Unix 时间戳秒数表示。
    pub mtime: u32,
    /// 条目数据，长度等于 `c_filesize`。
    pub data: &'a [u8],
}

impl<'a> CpioEntry<'a> {
    /// 返回 `c_mode` 中的文件类型位。
    pub const fn file_type(&self) -> u32 {
        self.mode & S_IFMT
    }

    /// 返回 `c_mode` 中的权限位，包括特殊权限位。
    pub const fn perms(&self) -> u32 {
        self.mode & 0o7777
    }

    /// 条目是否为普通文件。
    pub const fn is_file(&self) -> bool {
        self.file_type() == S_IFREG
    }

    /// 条目是否为目录。
    pub const fn is_dir(&self) -> bool {
        self.file_type() == S_IFDIR
    }

    /// 条目是否为符号链接。
    pub const fn is_symlink(&self) -> bool {
        self.file_type() == S_IFLNK
    }

    /// 返回符号链接的目标字节。其他类型的条目返回 `None`。
    pub const fn symlink_target(&self) -> Option<&'a [u8]> {
        if self.is_symlink() { Some(self.data) } else { None }
    }
}

/// 按归档顺序读取条目的迭代器。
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

/// 借用一段归档字节的只读视图。
#[derive(Clone, Copy, Debug)]
pub struct CpioArchive<'a> {
    bytes: &'a [u8],
}

impl<'a> CpioArchive<'a> {
    /// 借用输入字节，在遍历时解析条目。
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    /// 遍历至第一个 `TRAILER!!!`。遇到格式错误时产出一次错误后停止。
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

    // 对齐前先确认端点在切片内，确保加法不溢出。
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
