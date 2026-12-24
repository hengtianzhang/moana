//! Build the CPIO newc boot image for the loader.

use std::io::{self, Error, ErrorKind, Write};
use std::path::Path;
use std::{fs, process};

use moa_align::align_up;

const FILE: u32 = 0o100644;
const SYMLINK: u32 = 0o120777;
const TRAILER: &str = "TRAILER!!!";

pub(crate) fn write_kernel(
    output: &Path,
    kernels: &[(&str, &Path)],
    root: &Path,
    core_groups: impl IntoIterator<Item = usize>,
) -> io::Result<()> {
    let mut archive = Vec::new();
    for &(name, kernel) in kernels {
        entry(&mut archive, &format!("elf/{name}"), FILE, &fs::read(kernel)?)?;
    }
    entry(&mut archive, "elf/root", FILE, &fs::read(root)?)?;
    for (cpu, group) in core_groups.into_iter().enumerate() {
        let &(name, _) = kernels.get(group).ok_or_else(|| {
            Error::new(ErrorKind::InvalidInput, format!("CPU{cpu} has no kernel for group {group}"))
        })?;
        entry(
            &mut archive,
            &format!("kernel/cpu{cpu}"),
            SYMLINK,
            format!("../elf/{name}").as_bytes(),
        )?;
        entry(&mut archive, &format!("root_task/cpu{cpu}"), SYMLINK, b"../elf/root")?;
    }
    entry(&mut archive, TRAILER, 0, &[])?;
    write_if_changed(output, &archive)
}

pub(crate) fn write_app(output: &Path, files: &[(&str, &Path)], capacity: u64) -> io::Result<()> {
    let mut archive = Vec::new();
    for &(name, path) in files {
        entry(&mut archive, name, FILE, &fs::read(path)?)?;
    }
    entry(&mut archive, TRAILER, 0, &[])?;
    if archive.len() as u64 > capacity {
        return Err(Error::other(format!(
            "app.pkg needs {} bytes, shared RAM capacity is {capacity} bytes",
            archive.len()
        )));
    }
    write_if_changed(output, &archive)
}

pub(crate) fn write_if_changed(path: &Path, bytes: &[u8]) -> io::Result<()> {
    match fs::read(path) {
        Ok(previous) if previous == bytes => return Ok(()),
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {},
    }
    let temporary = path.with_extension(format!("tmp-{}", process::id()));
    let result = fs::write(&temporary, bytes).and_then(|()| fs::rename(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

fn entry(archive: &mut Vec<u8>, name: &str, mode: u32, bytes: &[u8]) -> io::Result<()> {
    let size = u32::try_from(bytes.len()).map_err(Error::other)?;
    let namesize = u32::try_from(name.len() + 1).map_err(Error::other)?;
    archive.extend_from_slice(b"070701");
    for field in [0, mode, 0, 0, 1, 0, size, 0, 0, 0, 0, namesize, 0] {
        write!(archive, "{field:08x}")?;
    }
    archive.extend_from_slice(name.as_bytes());
    archive.push(0);
    archive.resize(align_up(archive.len(), 4), 0);
    archive.extend_from_slice(bytes);
    archive.resize(align_up(archive.len(), 4), 0);
    Ok(())
}
