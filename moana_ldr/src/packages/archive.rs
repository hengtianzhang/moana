//! Parse image bindings in the kernel package based on logical CPU number.

use moa_cpio::{CpioArchive, CpioEntry};

const KERNEL_BINDING: &[u8] = b"kernel/cpu";
const ROOT_BINDING: &[u8] = b"root_task/cpu";

pub(super) fn images<'a>(archive: &CpioArchive<'a>, cpuid: usize) -> (&'a [u8], &'a [u8]) {
    let mut kernel = None;
    let mut root = None;
    for entry in archive.entries() {
        let entry = entry.expect("invalid kernel.pkg archive");
        if matches_cpu(entry.name, KERNEL_BINDING, cpuid) {
            assert!(
                kernel.replace(target(&entry)).is_none(),
                "duplicate kernel/cpu{cpuid} binding"
            );
        }
        if matches_cpu(entry.name, ROOT_BINDING, cpuid) {
            assert!(
                root.replace(target(&entry)).is_none(),
                "duplicate root_task/cpu{cpuid} binding"
            );
        }
    }
    let kernel = kernel.unwrap_or_else(|| panic!("missing kernel/cpu{cpuid} binding"));
    let root = root.unwrap_or_else(|| panic!("missing root_task/cpu{cpuid} binding"));

    let mut kernel_image = None;
    let mut root_image = None;
    for entry in archive.entries() {
        let entry = entry.expect("invalid kernel.pkg archive");
        if entry.name == kernel {
            assert!(entry.is_file(), "kernel/cpu{cpuid} must point to a file");
            assert!(
                kernel_image.replace(entry.data).is_none(),
                "duplicate kernel image for CPU{cpuid}"
            );
        }
        if entry.name == root {
            assert!(entry.is_file(), "root_task/cpu{cpuid} must point to a file");
            assert!(
                root_image.replace(entry.data).is_none(),
                "duplicate root task image for CPU{cpuid}"
            );
        }
    }
    (
        kernel_image.unwrap_or_else(|| panic!("missing kernel image for CPU{cpuid}")),
        root_image.unwrap_or_else(|| panic!("missing root task image for CPU{cpuid}")),
    )
}

fn matches_cpu(path: &[u8], prefix: &[u8], cpuid: usize) -> bool {
    let Some(digits) = path.strip_prefix(prefix) else { return false };
    if digits.is_empty() || (digits.len() > 1 && digits[0] == b'0') {
        return false;
    }
    let id = digits.iter().try_fold(0usize, |id, &digit| {
        if digit.is_ascii_digit() {
            id.checked_mul(10)?.checked_add(usize::from(digit - b'0'))
        } else {
            None
        }
    });
    id == Some(cpuid)
}

fn target<'a>(entry: &CpioEntry<'a>) -> &'a [u8] {
    let destination = entry.symlink_target().expect("CPU binding must be a symlink");
    let name = destination.strip_prefix(b"../elf/").expect("CPU binding must point into elf/");
    assert!(
        !name.is_empty() && !matches!(name, b"." | b"..") && !name.contains(&b'/'),
        "CPU binding must name a file directly under elf/"
    );
    &destination[3..]
}
