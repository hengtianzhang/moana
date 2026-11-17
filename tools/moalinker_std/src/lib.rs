//! 用户程序 build.rs 使用的静态 ELF 链接支持。
//!
//! 调用 [`genlinker`] 生成链接脚本并向 Cargo 传入脚本路径。
//! 通用编译与链接参数由用户工程的 `.cargo/config.toml` 提供。
//! 用户程序使用 aarch64-unknown-none、静态重定位和 local-exec TLS，
//! 以 release profile 构建。
//! 加载者按 `PT_LOAD` 映射并清零 `p_memsz` 超出 `p_filesz` 的部分，
//! 再提供按 16 字节对齐的初始栈和 x0 参数，栈空间须足以容纳 TLS 与运行时栈帧。
//! `_start` 固定预留并初始化首线程 TLS，然后设置 TP，不依赖加载者提供的初始 TP。

use std::path::PathBuf;
use std::{env, fs, io};

use moa_sizes::Sizes;

/// 生成用户链接脚本并传入脚本路径，只接受 `AArch64` 裸机用户态目标。
///
/// 固定从 `0x0040_0000` 链接，按 4 KiB 分隔读写执行权限。
/// TLS 模板只读映射，线程实例由运行库或线程创建者提供存储。
/// 构造与析构表保留在只读段，按数字优先级排序，无后缀的条目排在最后。
///
/// # Errors
///
/// 目标不受支持、缺少 Cargo 环境变量或写入链接脚本失败时返回错误。
pub fn genlinker() -> io::Result<()> {
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let abi = env::var("CARGO_CFG_TARGET_ABI").unwrap_or_default();
    if arch != "aarch64" || os != "none" || !abi.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "expected aarch64-unknown-none"));
    }
    let out =
        PathBuf::from(env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("missing OUT_DIR"))?);
    let path = out.join("moana-user.lds");
    fs::write(&path, render())?;
    println!("cargo::rustc-link-arg=-T{}", path.display());
    Ok(())
}

fn render() -> String {
    include_str!("user.lds").replace("@PAGE_SIZE@", &u64::SZ_4K.to_string())
}

#[cfg(test)]
mod tests {
    use std::fmt::Write;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output};
    use std::{env, fs, process};

    use moa_sizes::Sizes;
    use moaboards::AARCH64;

    use super::render;

    #[derive(Debug)]
    struct Header {
        kind: u32,
        flags: u32,
        offset: usize,
        address: u64,
        file_size: u64,
        memory_size: u64,
        align: u64,
    }

    impl Header {
        fn bytes<'a>(&self, elf: &'a [u8], address: u64, size: usize) -> Option<&'a [u8]> {
            let offset = usize::try_from(address.checked_sub(self.address)?).ok()?;
            if offset.checked_add(size)? > usize::try_from(self.file_size).ok()? {
                return None;
            }
            elf.get(self.offset + offset..self.offset + offset + size)
        }
    }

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

    fn headers(elf: &[u8]) -> Vec<Header> {
        let offset = number(elf, 32);
        let stride = usize::from(half(elf, 54));
        (0..usize::from(half(elf, 56)))
            .map(|index| {
                let header = offset + index * stride;
                Header {
                    kind: u32::from_le_bytes(elf[header..header + 4].try_into().unwrap()),
                    flags: u32::from_le_bytes(elf[header + 4..header + 8].try_into().unwrap()),
                    offset: number(elf, header + 8),
                    address: word(elf, header + 16),
                    file_size: word(elf, header + 32),
                    memory_size: word(elf, header + 40),
                    align: word(elf, header + 48),
                }
            })
            .collect()
    }

    fn find(symbols: &[(String, u64)], name: &str) -> u64 {
        symbols.iter().find(|(key, _)| key == name).unwrap_or_else(|| panic!("missing {name}")).1
    }

    fn bytes_at(elf: &[u8], address: u64, size: usize, flags: u32) -> &[u8] {
        for header in headers(elf).iter().filter(|header| header.kind == 1) {
            if let Some(bytes) = header.bytes(elf, address, size) {
                assert_eq!(header.flags, flags, "permissions at {address:#x}");
                return bytes;
            }
        }
        panic!("no file-backed load segment at {address:#x}");
    }

    fn check_loads(elf: &[u8]) {
        assert_eq!(&elf[..6], b"\x7fELF\x02\x01");
        assert_eq!(half(elf, 16), 2);
        assert_eq!(half(elf, 18), 183);
        assert_eq!(word(elf, 24), u64::SZ_4M);
        let headers = headers(elf);
        assert!(headers.iter().all(|header| !matches!(header.kind, 2 | 3 | 0x6474_e552)));
        assert!(headers.iter().any(|header| header.kind == 0x6474_e551 && header.flags == 6));
        let loads: Vec<_> = headers.iter().filter(|h| h.kind == 1 && h.memory_size != 0).collect();
        for (index, load) in loads.iter().enumerate() {
            assert!(load.file_size <= load.memory_size);
            assert!(load.offset as u64 + load.file_size <= elf.len() as u64);
            assert!(load.align.is_power_of_two());
            assert_eq!(load.address % load.align, load.offset as u64 % load.align);
            assert!(matches!(load.flags, 4..=6));
            let start = moa_align::align_down(load.address, u64::SZ_4K);
            let end = moa_align::align_up(load.address + load.memory_size, u64::SZ_4K);
            for other in &loads[..index] {
                let other_start = moa_align::align_down(other.address, u64::SZ_4K);
                let other_end = moa_align::align_up(other.address + other.memory_size, u64::SZ_4K);
                assert!(
                    start >= other_end || other_start >= end,
                    "load pages overlap: {load:?}, {other:?}"
                );
            }
        }
        bytes_at(elf, word(elf, 24), 4, 5);
    }

    fn check_layout(elf: &[u8], layout: Layout) {
        check_loads(elf);
        let symbols = symbols(elf);
        assert_eq!(word(bytes_at(elf, find(&symbols, "ro_value"), 8, 4), 0), 42);
        let loads = headers(elf).into_iter().filter(|h| h.kind == 1 && h.memory_size != 0).count();
        assert_eq!(loads, if layout.data { 3 } else { 2 }, "{layout:?}");
        if layout.data {
            let data = find(&symbols, "data_value");
            let bss = find(&symbols, "bss_value");
            assert_eq!(word(bytes_at(elf, data, 8, 6), 0), 99);
            assert!(headers(elf).iter().any(|h| {
                h.kind == 1
                    && h.flags == 6
                    && bss >= h.address + h.file_size
                    && bss + 8 <= h.address + h.memory_size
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

    fn check_tls(elf: &[u8], symbols: &[(String, u64)], layout: Layout) {
        let headers = headers(elf);
        let mut tls_headers = headers.iter().filter(|header| header.kind == 7);
        let tls = tls_headers.next();
        assert!(tls_headers.next().is_none());
        let start = find(symbols, "__tdata_start");
        let data_end = find(symbols, "__tdata_end");
        let end = find(symbols, "__tbss_end");
        if layout.tdata.is_none() && layout.tbss.is_none() {
            assert!(tls.is_none_or(|header| header.file_size == 0 && header.memory_size == 0));
            assert_eq!(start, data_end);
            assert_eq!(start, end);
            assert_eq!(find(symbols, "__tls_align"), u64::SZ_16);
            return;
        }
        let tls = tls.unwrap();
        let align = u64::from(layout.tdata.unwrap_or(1).max(layout.tbss.unwrap_or(1)));
        assert_eq!(tls.align, align, "{layout:?}");
        assert!(moa_align::is_aligned(tls.address, align));
        assert_eq!(find(symbols, "__tls_align"), align.max(u64::SZ_16));
        assert_eq!(start, tls.address);
        assert_eq!(data_end - start, tls.file_size);
        assert_eq!(end - start, tls.memory_size);
        assert_eq!(tls.file_size, if layout.tdata.is_some() { 8 } else { 0 });
        let zero_offset = if layout.tdata.is_some() {
            let zero_align = u64::from(layout.tbss.unwrap_or(1));
            moa_align::align_up(u64::SZ_8, zero_align)
        } else {
            0
        };
        assert_eq!(
            tls.memory_size,
            if layout.tbss.is_some() { zero_offset + u64::SZ_64 } else { u64::SZ_8 }
        );
        if layout.tdata.is_some() {
            let template = bytes_at(elf, start, 8, 4);
            assert_eq!(word(template, 0), 123);
            assert_eq!(tls.bytes(elf, start, 8), Some(template));
        }
        for (name, present, offset) in
            [("tdata", layout.tdata, 0), ("tbss", layout.tbss, zero_offset)]
        {
            if present.is_some() {
                let instructions = bytes_at(elf, find(symbols, &format!("{name}_offset")), 8, 5);
                let high = u32::from_le_bytes(instructions[..4].try_into().unwrap());
                let low = u32::from_le_bytes(instructions[4..].try_into().unwrap());
                // 解码链接后指令中的 TPREL 偏移，核对 ABI 头部与模板内偏移。
                assert_eq!(high & !0x003f_fc00, 0x9140_0000);
                assert_eq!(low & !0x003f_fc00, 0x9100_0000);
                let actual = (((high >> 10) & 0xfff) << 12) + ((low >> 10) & 0xfff);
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
