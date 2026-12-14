//! 从仓库源码和目标配置创建独立 workspace。

use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write as _};
use std::path::Path;
use std::process::Command;

use moaqemu::Qemu;
use moatargets::{BuildConfig, Scope, TargetId};

use crate::board::{Board, PROJECT_APP_RAM};

include!(concat!(env!("OUT_DIR"), "/assets.rs"));
include!(concat!(env!("OUT_DIR"), "/examples.rs"));

const KERNEL: &str = include_str!("../templates/kernel.rs");
const KERNEL_BUILD: &str = include_str!("../templates/kernel_build.rs");
const LOADER: &str = include_str!("../templates/loader.rs");
const LOADER_BUILD: &str = include_str!("../templates/loader_build.rs");
const USER: &str = include_str!("../templates/user.rs");
const EXAMPLE_XTASK: &str = include_str!("../templates/run.rs");
const PACKAGE: &str = include_str!("../templates/package.rs");
const PROJECT_XTASK: &str = include_str!("../templates/verify.rs");
const CARGO_CONFIG: &str = include_str!("../templates/cargo.config.toml");
const CARGO_SUPPORT: &str = include_str!("../templates/cargo.rs");

#[derive(Clone, Copy)]
pub(crate) enum Kind {
    Examples(TargetId),
    Project(TargetId),
}

impl Kind {
    const fn target(self) -> TargetId {
        match self {
            Self::Examples(target) | Self::Project(target) => target,
        }
    }
}

pub(crate) fn create(path: &Path, kind: Kind, local: Option<&Path>, git: bool) -> io::Result<()> {
    let target = kind.target();
    if matches!(kind, Kind::Examples(_)) && Qemu::for_target(target).is_none() {
        return Err(io::Error::other(format!("{} is not a QEMU example target", target.name())));
    }
    let board = Board::new(target)
        .map_err(|error| io::Error::other(format!("target {}: {error}", target.name())))?;
    let local = local.map(Path::canonicalize).transpose()?;
    let build = &board.qemu.target.build;
    let manifest = workspace(kind, build, local.as_deref())?;
    init_directory(path)?;
    if git {
        init_git(path)?;
    }
    write(path, "Cargo.toml", &manifest)?;
    write(path, ".gitignore", "/target\n")?;
    for file in [".editorconfig", ".gitattributes", "rust-toolchain.toml"] {
        write(path, file, asset(file))?;
    }
    write(path, ".cargo/config.toml", CARGO_CONFIG)?;
    let is_example = matches!(kind, Kind::Examples(_));
    write(
        path,
        "kernel/Cargo.toml",
        &member("kernel", "moana.workspace = true", "moalinker.workspace = true"),
    )?;
    write(path, "kernel/src/main.rs", &format!("{KERNEL}\n{}", board.kernel_source(is_example)))?;
    write(path, "kernel/build.rs", KERNEL_BUILD)?;
    let mut loader =
        member("loader", "moana_ldr.workspace = true", "moalinker_ldr.workspace = true");
    if is_example {
        loader.push_str("\n[features]\n");
        for (name, _) in EXAMPLES.iter().flat_map(|(_, items)| *items) {
            writeln!(loader, "example-{name} = []").unwrap();
        }
    }
    write(path, "loader/Cargo.toml", &loader)?;
    write(path, "loader/src/main.rs", &format!("{LOADER}\n{}", board.loader_source(is_example)))?;
    write(
        path,
        "loader/build.rs",
        &format!("{LOADER_BUILD}\nconst LOAD_ADDRESS: u64 = {:#x};\n", Qemu::KERNEL_LOAD_ADDRESS),
    )?;
    write(path, "xtask/src/targets.rs", &target_source(&board, is_example))?;
    match kind {
        Kind::Examples(target) => examples(path, target)?,
        Kind::Project(_) => project(path, &board)?,
    }
    println!("Created workspace at {}", path.display());
    Ok(())
}

fn init_directory(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)?;
    if path.read_dir()?.next().transpose()?.is_some() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("destination is not empty: {}", path.display()),
        ));
    }
    Ok(())
}

fn init_git(path: &Path) -> io::Result<()> {
    let status = Command::new("git")
        .args(["init", "--quiet", "--initial-branch=main"])
        .current_dir(path)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_COMMON_DIR")
        .status()
        .map_err(|error| {
            io::Error::other(format!("start git init (use --no-git to skip): {error}"))
        })?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("git init in {} exited with {status}", path.display())))
    }
}

fn write(root: &Path, file: &str, content: &str) -> io::Result<()> {
    let path = root.join(file);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::File::create_new(path)?.write_all(content.as_bytes())
}

fn asset(name: &str) -> &'static str {
    FILES
        .iter()
        .find_map(|(key, text)| (*key == name).then_some(*text))
        .unwrap_or_else(|| panic!("missing bundled file {name}"))
}

fn copy_tree(root: &Path, source: &str, dest: &str) -> io::Result<()> {
    for (path, text) in FILES {
        let Some(file) = path.strip_prefix(source).and_then(|tail| tail.strip_prefix('/')) else {
            continue;
        };
        let path = format!("{dest}/{file}");
        if file == "Cargo.toml" {
            let manifest = text
                .replace("authors.workspace = true\n", "")
                .replace("repository.workspace = true\n", "")
                .replace("publish = false", "publish.workspace = true")
                .replace("name = \"qexample\"", "name = \"user\"");
            write(root, &path, &manifest)?;
        } else {
            write(root, &path, text)?;
        }
    }
    Ok(())
}

fn member(name: &str, deps: &str, build: &str) -> String {
    format!(
        "[package]\nname = {name:?}\nversion.workspace = true\nedition.workspace = true\nlicense.workspace = true\nrust-version.workspace = true\npublish.workspace = true\nbuild = \"build.rs\"\n\n[dependencies]\n{deps}\n\n[build-dependencies]\n{build}\n\n[lints]\nworkspace = true\n"
    )
}

fn xtask(root: &Path, dependencies: &str, entry: &str) -> io::Result<()> {
    let manifest = format!(
        "[package]\nname = \"xtask\"\nversion.workspace = true\nedition.workspace = true\nlicense.workspace = true\nrust-version.workspace = true\npublish.workspace = true\n\n[dependencies]\nmoa_align.workspace = true\n\n{dependencies}\n\nclap.workspace = true\nserde_json.workspace = true\n\n[lints]\nworkspace = true\n"
    );
    write(root, "xtask/Cargo.toml", &manifest)?;
    write(root, "xtask/src/main.rs", entry)?;
    write(root, "xtask/src/cargo.rs", CARGO_SUPPORT)
}

fn examples(root: &Path, target: TargetId) -> io::Result<()> {
    copy_tree(root, "examples/qruntime", "crates/qruntime")?;
    copy_tree(root, "examples/qsupport", "crates/qsupport")?;
    copy_tree(root, "examples/qexample", "user")?;
    xtask(
        root,
        "moaqemu.workspace = true\nmoatargets.workspace = true\nmoaterm.workspace = true",
        EXAMPLE_XTASK,
    )?;
    write(root, "xtask/src/package.rs", PACKAGE)?;

    let mut catalog = String::from("//! 来自示例入口注释的目录。\n\n");
    writeln!(catalog, "pub(crate) const TARGET: &str = {:?};\n", target.name()).unwrap();
    catalog.push_str(include_str!(concat!(env!("OUT_DIR"), "/examples.rs")));
    write(root, "xtask/src/catalog.rs", &catalog)?;
    write(root, "README.md", include_str!("../templates/examples.md"))
}

fn project(root: &Path, board: &Board) -> io::Result<()> {
    write(root, "rustfmt.toml", asset("rustfmt.toml"))?;
    write(root, "clippy.toml", asset("clippy.toml"))?;
    xtask(root, "moaterm.workspace = true", PROJECT_XTASK)?;
    write(root, "xtask/src/package.rs", PACKAGE)?;
    for name in ["root", "apps"] {
        write(
            root,
            &format!("user/{name}/Cargo.toml"),
            &member(name, "moana_std.workspace = true", "moalinker_std.workspace = true"),
        )?;
        let build = asset("examples/qexample/build.rs")
            .replace("生成示例根任务的链接脚本", "生成用户程序的链接脚本");
        write(root, &format!("user/{name}/build.rs"), &build)?;
    }
    for entry in ["user/root/src/main.rs", "user/apps/src/bin/app1.rs", "user/apps/src/bin/app2.rs"]
    {
        write(root, entry, USER)?;
    }
    write(
        root,
        "README.md",
        &include_str!("../templates/project.md").replace("@TARGET@", board.qemu.target.name),
    )
}

fn target_source(board: &Board, examples: bool) -> String {
    let mut source = String::from("//! 板型构建计划。\n");
    let build = &board.qemu.target.build;
    let kernel_flags = board.core.rustflags(Scope::Kernel);
    let user_flags = board.core.rustflags(Scope::User);
    for (name, triple, flags) in [
        ("KERNEL", build.kernel.triple, kernel_flags.as_slice()),
        ("LOADER", board.loader.target_triple(), board.loader.rustflags()),
        ("USER", build.user.triple, user_flags.as_slice()),
    ] {
        writeln!(source, "\npub(crate) const {name}_TARGET: &str = {triple:?};").unwrap();
        writeln!(source, "pub(crate) const {name}_RUSTFLAGS: &[&str] = &[").unwrap();
        for flag in flags {
            writeln!(source, "    {flag:?},").unwrap();
        }
        source.push_str("];\n");
    }
    if !examples {
        writeln!(source, "\npub(crate) const CPU_COUNT: usize = {};", board.cpus.len()).unwrap();
        writeln!(source, "pub(crate) const APP_PACKAGE_LIMIT: u64 = {PROJECT_APP_RAM};").unwrap();
    }
    source
}

fn workspace(kind: Kind, build: &BuildConfig, local: Option<&Path>) -> io::Result<String> {
    let members = match kind {
        Kind::Examples(_) => "[\"crates/*\", \"kernel\", \"loader\", \"user\", \"xtask\"]",
        Kind::Project(_) => "[\"kernel\", \"loader\", \"user/root\", \"user/apps\", \"xtask\"]",
    };
    let mut result = format!(
        "cargo-features = [\"trim-paths\"]\n\n[workspace]\nresolver = \"3\"\nmembers = {members}\n\n[workspace.package]\nversion = \"0.1.0\"\nedition = \"2024\"\nlicense = {:?}\nrust-version = {:?}\npublish = false\n\n[workspace.dependencies]\n",
        env!("CARGO_PKG_LICENSE"),
        env!("CARGO_PKG_RUST_VERSION"),
    );
    dependencies(&mut result, kind, local)?;
    writeln!(result, "\n{LINTS}").unwrap();
    let p = &build.release;
    writeln!(result,
        "\n[profile.release]\nopt-level = {}\ndebug = {}\nsplit-debuginfo = {:?}\nstrip = {:?}\ndebug-assertions = {}\noverflow-checks = {}\npanic = {:?}\nlto = {:?}\nincremental = {}\ncodegen-units = {}\ntrim-paths = {:?}",
        p.opt_level, p.debug, p.split_debuginfo, p.strip, p.debug_assertions, p.overflow_checks,
        p.panic, p.lto, p.incremental, p.codegen_units, p.trim_paths
    ).unwrap();
    Ok(result)
}

fn dependencies(result: &mut String, kind: Kind, local: Option<&Path>) -> io::Result<()> {
    result.push_str("# crates\n");
    if matches!(kind, Kind::Examples(_)) {
        result.push_str("qruntime = { path = \"crates/qruntime\", default-features = false }\nqsupport = { path = \"crates/qsupport\", default-features = false }\n");
    }

    result.push_str("\n# loader\n");
    write_dependencies(result, local, [
        ("moana_ldr", "moana_ldr"),
        ("moalinker_ldr", "tools/moalinker_ldr"),
    ])?;

    result.push_str("\n# kernel\n");
    write_dependencies(result, local, [("moana", "moana"), ("moalinker", "tools/moalinker")])?;

    result.push_str("\n# user\n");
    write_dependencies(result, local, [
        ("moana_std", "moana_std"),
        ("moalinker_std", "tools/moalinker_std"),
    ])?;

    result.push_str("\n# xtask\n");
    write_dependencies(result, local, [("moa_align", "crates/moa_align")])?;
    let xtask: &[(&str, &str)] = match kind {
        Kind::Examples(_) => &[
            ("moaqemu", "tools/moaqemu"),
            ("moatargets", "tools/moatargets"),
            ("moaterm", "tools/moaterm"),
        ],
        Kind::Project(_) => &[("moaterm", "tools/moaterm")],
    };
    write_dependencies(result, local, xtask.iter().copied())?;
    result.push_str(
        "\n# 第三方依赖（std）\nclap = { version = \"4\", features = [\"derive\"] }\nserde_json = \"1.0\"\n",
    );
    Ok(())
}

fn write_dependencies(
    result: &mut String,
    local: Option<&Path>,
    entries: impl IntoIterator<Item = (&'static str, &'static str)>,
) -> io::Result<()> {
    let series = concat!(env!("CARGO_PKG_VERSION_MAJOR"), ".", env!("CARGO_PKG_VERSION_MINOR"));
    let version = if env!("CARGO_PKG_VERSION_PATCH") == "0"
        && env!("CARGO_PKG_VERSION_PRE").is_empty()
        && series != "0.0"
    {
        series
    } else {
        env!("CARGO_PKG_VERSION")
    };
    for (name, path) in entries {
        if let Some(root) = local {
            let path = root.join(path);
            if !path.join("Cargo.toml").is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("missing package {name} in {}", root.display()),
                ));
            }
            let text = path.to_str().ok_or_else(|| io::Error::other("local path must be UTF-8"))?;
            let escaped = serde_json::to_string(text).map_err(io::Error::other)?;
            writeln!(result, "{name} = {{ path = {escaped}, default-features = false }}").unwrap();
        } else {
            writeln!(result, "{name} = {{ version = {version:?}, default-features = false }}")
                .unwrap();
        }
    }
    Ok(())
}
