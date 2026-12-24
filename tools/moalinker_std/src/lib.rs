//! Static ELF linking support for user programs.
//!
//! Call [`genlinker`] in the user program's `build.rs`, with build arguments provided by the build
//! command. Load each `PT_LOAD` segment and zero the tail from `p_filesz` to `p_memsz`. The initial
//! stack follows `PT_GNU_STACK`. When the kernel starts the root task, SP and `x0` both point to
//! the boot information.

use std::io::{self, Error};
use std::path::PathBuf;
use std::{env, fs};

use moa_boot::{ROOT_TASK_STACK_SIZE, USER_LINK_BASE, USER_STACK_TOP};
use moa_sizes::Sizes;

/// Generate the user program's linker script and pass its path to the linker.
///
/// Generate the script only for `aarch64-unknown-none`.
/// Link at [`USER_LINK_BASE`] and separate regions with different access permissions on 4 KiB
/// boundaries.
/// Map the TLS template read-only. The runtime or thread creator supplies storage for each thread's
/// instance.
/// Keep constructor and destructor tables in the read-only segment. Sort entries by numeric
/// priority, placing entries without a suffix last.
///
/// # Errors
///
/// Returns an error if `OUT_DIR` is missing or if writing the linker script fails.
pub fn genlinker() -> io::Result<()> {
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let abi = env::var("CARGO_CFG_TARGET_ABI").unwrap_or_default();
    if arch != "aarch64" || os != "none" || !abi.is_empty() {
        return Ok(());
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").ok_or_else(|| Error::other("missing OUT_DIR"))?);
    let path = out.join("moana-user.lds");
    fs::write(&path, render())?;
    println!("cargo::rustc-link-arg=-zmax-page-size={}", u64::SZ_4K);
    println!("cargo::rustc-link-arg=-T{}", path.display());
    Ok(())
}

fn render() -> String {
    include_str!("user.lds")
        .replace("@USER_LINK_BASE@", &format!("{USER_LINK_BASE:#x}"))
        .replace("@USER_STACK_TOP@", &format!("{USER_STACK_TOP:#x}"))
        .replace("@PAGE_SIZE@", &u64::SZ_4K.to_string())
        .replace("@ROOT_TASK_STACK_SIZE@", &ROOT_TASK_STACK_SIZE.to_string())
}

#[cfg(test)]
mod tests {
    use std::fmt::Write;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output};
    use std::{env, fs, process};

    use moa_boot::{ROOT_TASK_STACK_SIZE, USER_LINK_BASE, USER_STACK_TOP};
    use moa_elf::{Elf64, PT_GNU_STACK, PT_TLS, ProgramHeader, SegmentFlags};
    use moa_sizes::Sizes;
    use moatargets::AARCH64;

    use super::render;

    #[derive(Clone, Copy, Debug)]
    struct Layout {
        arrays: bool,
        data: bool,
        tdata: Option<u32>,
        tbss: Option<u32>,
    }

    impl Layout {
        fn assembly(self) -> String {
            let mut source = String::from(
                ".text\n.globl _start\n_start:\nadr x0, ro_value\n\
                 .section .rodata,\"a\",%progbits\n.globl ro_value\nro_value: .quad 42\n",
            );
            if self.data {
                source.push_str(
                    ".text\nadr x0, data_value\nadr x0, bss_value\n\
                     .data\n.globl data_value\ndata_value: .quad 99\n\
                     .bss\n.balign 8\n.globl bss_value\nbss_value: .space 8\n",
                );
            }
            if self.arrays {
                source.push_str(
                    ".text\nadr x0, const_pointer\n\
                     .section .data.rel.ro,\"aw\",%progbits\n\
                     .globl const_pointer\nconst_pointer: .quad init_low\n",
                );
                for kind in ["init", "fini"] {
                    for (suffix, function) in
                        [("", "init_default"), (".1002", "init_high"), (".101", "init_low")]
                    {
                        writeln!(source, ".section .{kind}_array{suffix},\"aw\",%{kind}_array\n.balign 8\n.quad {function}").unwrap();
                    }
                }
            }
            for (name, align, contents) in
                [("tdata", self.tdata, ".quad 123"), ("tbss", self.tbss, ".space 64")]
            {
                if let Some(align) = align {
                    let kind = if name == "tbss" { "nobits" } else { "progbits" };
                    writeln!(source, ".text\nbl {name}_offset\n.section .{name},\"awT\",%{kind}\n.balign {align}\n.globl {name}_value\n{name}_value: {contents}").unwrap();
                }
            }
            source.push_str(".text\n1: b 1b\n");
            for (name, present) in [("tdata", self.tdata), ("tbss", self.tbss)] {
                if present.is_some() {
                    writeln!(source, ".globl {name}_offset\n{name}_offset:\nadd x0, x0, :tprel_hi12:{name}_value\nadd x0, x0, :tprel_lo12_nc:{name}_value\nret").unwrap();
                }
            }
            source.push_str(
                ".globl init_low, init_high, init_default\n\
                 init_low: ret\ninit_high: ret\ninit_default: ret\n",
            );
            source
        }
    }

    struct Linker {
        dir: PathBuf,
        bin: PathBuf,
    }

    impl Linker {
        fn new() -> Self {
            let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
            let sysroot = run(Command::new(&rustc).args(["--print", "sysroot"]));
            let version = run(Command::new(&rustc).arg("-vV"));
            let version = String::from_utf8(version.stdout).unwrap();
            let host = version.lines().find_map(|line| line.strip_prefix("host: ")).unwrap();
            let bin = Path::new(String::from_utf8(sysroot.stdout).unwrap().trim())
                .join("lib/rustlib")
                .join(host)
                .join("bin");
            let dir = env::temp_dir().join(format!("moalinker-layout-{}", process::id()));
            fs::create_dir(&dir).unwrap();
            let linker = Self { dir, bin };
            fs::write(linker.dir.join("user.lds"), render()).unwrap();
            linker
        }

        fn build(&self, layout: Layout) -> Vec<u8> {
            let mut ir = String::new();
            for line in layout.assembly().lines() {
                writeln!(ir, "module asm \"{}\"", line.replace('"', "\\22")).unwrap();
            }
            let input = self.dir.join("input.ll");
            let object = self.dir.join("input.o");
            let executable = self.dir.join("user.elf");
            fs::write(&input, ir).unwrap();
            run(Command::new(self.bin.join("llc"))
                .args(["-O=3", "-mtriple=aarch64-unknown-none", "-filetype=obj"])
                .arg(&input)
                .arg("-o")
                .arg(&object));
            run(Command::new(self.bin.join("rust-lld"))
                .args(["-flavor", "gnu", "-T"])
                .arg(self.dir.join("user.lds"))
                .args(AARCH64.linker_args)
                .arg(&object)
                .arg("-o")
                .arg(&executable));
            fs::read(executable).unwrap()
        }
    }

    impl Drop for Linker {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.dir).expect("remove linker fixture");
        }
    }

    fn run(command: &mut Command) -> Output {
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{command:?}:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            output.stderr.is_empty(),
            "{command:?}:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    }

    fn word(bytes: &[u8], offset: usize) -> u64 {
        u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
    }

    fn half(bytes: &[u8], offset: usize) -> u16 {
        u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap())
    }

    fn number(bytes: &[u8], offset: usize) -> usize {
        usize::try_from(word(bytes, offset)).unwrap()
    }

    fn find(symbols: &[(String, u64)], name: &str) -> u64 {
        symbols.iter().find(|(key, _)| key == name).unwrap_or_else(|| panic!("missing {name}")).1
    }

    fn segment_bytes(header: ProgramHeader<'_>, address: u64, size: usize) -> Option<&[u8]> {
        let offset = usize::try_from(address.checked_sub(header.vaddr())?).ok()?;
        header.file_data()?.get(offset..offset.checked_add(size)?)
    }

    fn bytes_at(elf: Elf64<'_>, address: u64, size: usize, flags: u32) -> &[u8] {
        for header in elf.load_segments() {
            if let Some(bytes) = segment_bytes(header, address, size) {
                assert_eq!(header.flags().value(), flags, "permissions at {address:#x}");
                return bytes;
            }
        }
        panic!("no file-backed load segment at {address:#x}");
    }

    fn check_loads(elf: Elf64<'_>) {
        assert_eq!(elf.entry(), USER_LINK_BASE);
        assert!(elf.program_headers().all(|header| header.kind() != 0x6474_e552));
        let loads = elf.load_segments();
        for (index, load) in loads.clone().enumerate() {
            assert!(load.align().is_power_of_two());
            assert!(matches!(load.flags().value(), 4..=6));
            let start = moa_align::align_down(load.vaddr(), u64::SZ_4K);
            let end = moa_align::align_up(load.vaddr() + load.memsz(), u64::SZ_4K);
            for other in loads.clone().take(index) {
                let other_start = moa_align::align_down(other.vaddr(), u64::SZ_4K);
                let other_end = moa_align::align_up(other.vaddr() + other.memsz(), u64::SZ_4K);
                assert!(
                    start >= other_end || other_start >= end,
                    "load pages overlap: {load:?}, {other:?}"
                );
            }
        }
        bytes_at(elf, elf.entry(), 4, 5);
    }

    fn check_layout(bytes: &[u8], layout: Layout) {
        let elf = Elf64::parse(bytes).unwrap();
        check_loads(elf);
        let symbols = symbols(bytes);
        let mut stacks = elf.program_headers().filter(|header| header.kind() == PT_GNU_STACK);
        let stack = stacks.next().unwrap();
        assert!(stacks.next().is_none());
        assert_eq!(stack.flags(), SegmentFlags::READ | SegmentFlags::WRITE);
        assert_eq!(stack.filesz(), 0);
        assert_eq!(stack.memsz(), ROOT_TASK_STACK_SIZE as u64);
        assert_eq!(stack.vaddr() + stack.memsz(), USER_STACK_TOP);
        assert!(moa_align::is_aligned(stack.vaddr(), u64::SZ_4K));
        assert!(elf.load_segments().all(|load| load.vaddr() + load.memsz() <= stack.vaddr()));
        assert_eq!(word(bytes_at(elf, find(&symbols, "ro_value"), 8, 4), 0), 42);
        let loads = elf.load_segments().count();
        assert_eq!(loads, if layout.data { 3 } else { 2 }, "{layout:?}");
        if layout.data {
            let data = find(&symbols, "data_value");
            let bss = find(&symbols, "bss_value");
            assert_eq!(word(bytes_at(elf, data, 8, 6), 0), 99);
            assert!(elf.load_segments().any(|header| {
                let zero_fill = header.zero_fill().unwrap();
                header.flags().value() == 6 && bss >= zero_fill.start && bss + 8 <= zero_fill.end
            }));
        }
        for name in ["init", "fini"] {
            let start = find(&symbols, &format!("__{name}_array_start"));
            let end = find(&symbols, &format!("__{name}_array_end"));
            assert!(moa_align::is_aligned(start, u64::SZ_8));
            assert_eq!(end - start, if layout.arrays { 24 } else { 0 });
            if layout.arrays {
                let table = bytes_at(elf, start, 24, 4);
                for (index, function) in
                    ["init_low", "init_high", "init_default"].iter().enumerate()
                {
                    assert_eq!(word(table, index * 8), find(&symbols, function));
                }
                let pointer = bytes_at(elf, find(&symbols, "const_pointer"), 8, 4);
                assert_eq!(word(pointer, 0), find(&symbols, "init_low"));
            }
        }
        check_tls(elf, &symbols, layout);
    }

    fn check_tls(elf: Elf64<'_>, symbols: &[(String, u64)], layout: Layout) {
        let mut tls_headers = elf.program_headers().filter(|header| header.kind() == PT_TLS);
        let tls = tls_headers.next();
        assert!(tls_headers.next().is_none());
        let start = find(symbols, "__tdata_start");
        let data_end = find(symbols, "__tdata_end");
        let end = find(symbols, "__tbss_end");
        assert_eq!(find(symbols, "__tls_mem_size"), end - start);
        if layout.tdata.is_none() && layout.tbss.is_none() {
            assert!(tls.is_none_or(|header| header.filesz() == 0 && header.memsz() == 0));
            assert_eq!(start, data_end);
            assert_eq!(start, end);
            assert_eq!(find(symbols, "__tls_align"), u64::SZ_16);
            return;
        }
        let tls = tls.unwrap();
        let align = u64::from(layout.tdata.unwrap_or(1).max(layout.tbss.unwrap_or(1)));
        assert_eq!(tls.align(), align, "{layout:?}");
        assert!(moa_align::is_aligned(tls.vaddr(), align));
        assert_eq!(find(symbols, "__tls_align"), align.max(u64::SZ_16));
        assert_eq!(start, tls.vaddr());
        assert_eq!(data_end - start, tls.filesz());
        assert_eq!(end - start, tls.memsz());
        assert_eq!(tls.filesz(), if layout.tdata.is_some() { 8 } else { 0 });
        let zero_offset = if layout.tdata.is_some() {
            let zero_align = u64::from(layout.tbss.unwrap_or(1));
            moa_align::align_up(u64::SZ_8, zero_align)
        } else {
            0
        };
        assert_eq!(
            tls.memsz(),
            if layout.tbss.is_some() { zero_offset + u64::SZ_64 } else { u64::SZ_8 }
        );
        if layout.tdata.is_some() {
            let template = bytes_at(elf, start, 8, 4);
            assert_eq!(word(template, 0), 123);
            assert_eq!(segment_bytes(tls, start, 8), Some(template));
        }
        for (name, present, offset) in
            [("tdata", layout.tdata, 0), ("tbss", layout.tbss, zero_offset)]
        {
            if present.is_some() {
                let instructions = bytes_at(elf, find(symbols, &format!("{name}_offset")), 8, 5);
                let high = u32::from_le_bytes(instructions[..4].try_into().unwrap());
                let low = u32::from_le_bytes(instructions[4..].try_into().unwrap());
                // Decode TPREL offset in linked instruction, verify ABI header against offset in
                // template.
                // The linker can relax an ADD instruction with a zero high immediate to a NOP.
                let high_offset = if high == 0xd503_201f {
                    0
                } else {
                    assert_eq!(high & !0x003f_fc00, 0x9140_0000);
                    ((high >> 10) & 0xfff) << 12
                };
                assert_eq!(low & !0x003f_fc00, 0x9100_0000);
                let actual = high_offset + ((low >> 10) & 0xfff);
                assert_eq!(u64::from(actual), align.max(u64::SZ_16) + offset, "{layout:?}: {name}");
            }
        }
    }

    #[test]
    fn layout_boundaries_have_disjoint_pages_and_correct_tls_offsets() {
        let linker = Linker::new();
        for layout in [
            Layout { arrays: false, data: false, tdata: None, tbss: None },
            Layout { arrays: true, data: false, tdata: None, tbss: None },
            Layout { arrays: false, data: true, tdata: None, tbss: None },
            Layout { arrays: true, data: true, tdata: Some(8), tbss: Some(8) },
            Layout { arrays: true, data: true, tdata: Some(8), tbss: Some(64) },
            Layout { arrays: false, data: true, tdata: Some(8), tbss: Some(64) },
            Layout { arrays: true, data: true, tdata: Some(64), tbss: Some(8) },
            Layout { arrays: true, data: true, tdata: Some(8), tbss: Some(u32::SZ_8K) },
            Layout { arrays: true, data: true, tdata: None, tbss: Some(64) },
            Layout { arrays: true, data: true, tdata: Some(64), tbss: None },
        ] {
            check_layout(&linker.build(layout), layout);
        }
    }

    fn symbols(elf: &[u8]) -> Vec<(String, u64)> {
        let sections = number(elf, 40);
        let stride = usize::from(half(elf, 58));
        let count = usize::from(half(elf, 60));
        let mut symbols = Vec::new();
        for index in 0..count {
            let h = sections + index * stride;
            if u32::from_le_bytes(elf[h + 4..h + 8].try_into().unwrap()) != 2 {
                continue;
            }
            let string_index =
                usize::try_from(u32::from_le_bytes(elf[h + 40..h + 44].try_into().unwrap()))
                    .unwrap();
            let strings = number(elf, sections + string_index * stride + 24);
            let offset = number(elf, h + 24);
            let size = number(elf, h + 32);
            let entry_size = number(elf, h + 56);
            for symbol in (offset..offset + size).step_by(entry_size) {
                let name = usize::try_from(u32::from_le_bytes(
                    elf[symbol..symbol + 4].try_into().unwrap(),
                ))
                .unwrap();
                let bytes = &elf[strings + name..];
                let end = bytes.iter().position(|byte| *byte == 0).unwrap();
                symbols.push((
                    String::from_utf8(bytes[..end].to_vec()).unwrap(),
                    word(elf, symbol + 8),
                ));
            }
        }
        symbols
    }
}
