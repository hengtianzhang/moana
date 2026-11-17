//! 使用真实用户态目标、生产链接器和 QEMU EL0 验证线程上下文与程序入口的 TLS。
//!
//! 运行：`cargo test --release -p moana_std --test tls_entry`。
//! 需要工具链中的 aarch64-unknown-none、qemu-system-aarch64 和 timeout。
//! 构建产物留在 target/tls-entry 中，便于检查失败和最终 ELF。

use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::{env, fs};

use moaboards::AARCH64;

fn run(command: &mut Command) -> Output {
    let output = command.output().expect("start TLS regression command");
    assert!(
        output.status.success(),
        "{command:?}: {}\n{}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    output
}

fn project(root: &Path) -> PathBuf {
    let dir = root.join("target/tls-entry");
    fs::create_dir_all(&dir).unwrap();
    let mut manifest = String::from(
        "[package]\nname = \"tls-entry\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\
         [workspace]\n\
         [workspace.dependencies]\n# crates\n",
    );
    for (name, path) in [
        ("moa_align", "crates/moa_align"),
        ("moa_sizes", "crates/moa_sizes"),
        ("moana_std", "moana_std"),
    ] {
        writeln!(
            manifest,
            "{name} = {{ path = {:?}, default-features = false }}",
            root.join(path).to_str().unwrap(),
        )
        .unwrap();
    }
    writeln!(
        manifest,
        "\n# macros\n\n# tools\n\
         moalinker_std = {{ path = {:?}, default-features = false }}\n\n\
         # 第三方依赖（std）\n\n# 第三方 macro 依赖\n\
         [dependencies]\nmoa_align.workspace = true\nmoa_sizes.workspace = true\n\
         moana_std.workspace = true\n\
         [build-dependencies]\nmoalinker_std.workspace = true\n\
         [[bin]]\nname = \"tls-entry\"\npath = {:?}\n\
         [profile.release]\nopt-level = {}\nlto = {:?}\ncodegen-units = {}\npanic = {:?}\n\
         [lints]\nworkspace = true",
        root.join("tools/moalinker_std").to_str().unwrap(),
        root.join("moana_std/tests/fixtures/tls_entry.rs").to_str().unwrap(),
        AARCH64.release.opt_level,
        AARCH64.release.lto,
        AARCH64.release.codegen_units.unwrap(),
        AARCH64.release.panic,
    )
    .unwrap();
    let workspace = fs::read_to_string(root.join("Cargo.toml")).unwrap();
    // 生成工程沿用仓库 lint，不削弱目标侧测试源码的检查。
    let (_, lints) = workspace.split_once("[workspace.lints.rust]").unwrap();
    writeln!(manifest, "[workspace.lints.rust]{lints}").unwrap();
    fs::write(dir.join("Cargo.toml"), manifest).unwrap();
    fs::copy(root.join("Cargo.lock"), dir.join("Cargo.lock")).unwrap();
    fs::write(
        dir.join("build.rs"),
        "//! 使用生产链接脚本，并从测试引导入口启动。\n\
         fn main() {\n\
         moalinker_std::genlinker().unwrap();\n\
         println!(\"cargo::rustc-link-arg=--entry=__tls_test_boot\");\n\
         println!(\"cargo::rerun-if-env-changed=TLS_ENTRY_CASE\");\n}\n",
    )
    .unwrap();
    dir
}

#[test]
fn tls_is_ready_before_rust_thread_code_under_thin_lto() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let dir = project(root);
    let target = AARCH64.user.triple;
    let flags = AARCH64
        .rustc_args
        .iter()
        .map(|flag| (*flag).to_owned())
        .chain(AARCH64.linker_args.iter().map(|arg| format!("-Clink-arg={arg}")))
        .chain(["-Ztls-model=local-exec".to_owned()])
        .collect::<Vec<_>>()
        .join("\x1f");
    for case in ["thread", "thread_loop", "startup_zero", "startup_nonzero"] {
        for subcommand in ["build", "clippy"] {
            run(Command::new(env!("CARGO"))
                .current_dir(&dir)
                .args([subcommand, "--release", "--offline", "--target", target])
                .env("CARGO_TARGET_DIR", dir.join("target"))
                .env("CARGO_ENCODED_RUSTFLAGS", &flags)
                .env("TLS_ENTRY_CASE", case));
        }
        let executable = dir.join("target").join(target).join("release/tls-entry");
        run(Command::new("timeout")
            .args([
                "15s",
                "qemu-system-aarch64",
                "-machine",
                "raspi3b",
                "-display",
                "none",
                "-serial",
                "null",
                "-monitor",
                "none",
                "-semihosting-config",
                "enable=on,target=native,userspace=on",
                "-device",
            ])
            .arg(format!("loader,file={},cpu-num=0", executable.display())));
        println!("TLS entry passed in QEMU EL0: {case}");
        // 逐个保留最终 ELF，使四条路径均可单独反汇编。
        fs::copy(executable, dir.join(format!("{case}.elf"))).unwrap();
    }
}
