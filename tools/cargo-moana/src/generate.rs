//! 从仓库源码和目标配置创建独立 workspace。

use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write as _};
use std::path::Path;
use std::process::Command;

use moaqemu::Qemu;
use moatargets::{AARCH64, Scope, TargetId};

use crate::board::{Board, default_target};

include!(concat!(env!("OUT_DIR"), "/assets.rs"));

const KERNEL: &str = include_str!("../templates/kernel.rs");
const KERNEL_BUILD: &str = include_str!("../templates/kernel_build.rs");
const LOADER: &str = include_str!("../templates/loader.rs");
const LOADER_BUILD: &str = include_str!("../templates/loader_build.rs");
const USER: &str = include_str!("../templates/user.rs");
const EXAMPLE_XTASK: &str = include_str!("../templates/run.rs");
const PACKAGE: &str = include_str!("../templates/package.rs");

#[derive(Clone, Copy)]
pub(crate) enum Kind {
    Examples(Option<TargetId>),
    Project(TargetId),
}

impl Kind {
    const fn target(self) -> Option<TargetId> {
        match self {
            Self::Examples(target) => target,
            Self::Project(target) => Some(target),
        }
    }
}

pub(crate) fn create(path: &Path, kind: Kind, local: Option<&Path>, git: bool) -> io::Result<()> {
    let target = kind.target().unwrap_or_else(|| default_target("hello"));
    if matches!(kind, Kind::Examples(_)) && Qemu::for_target(target).is_none() {
        return Err(io::Error::other(format!("{} is not a QEMU example target", target.name())));
    }
    let board = Board::new(target, None)
        .map_err(|error| io::Error::other(format!("target {}: {error}", target.name())))?;
    let local = local.map(Path::canonicalize).transpose()?;
    let manifest = workspace(kind, local.as_deref())?;
    init_directory(path)?;
    if git {
        init_git(path)?;
    }
    write(path, "Cargo.toml", &manifest)?;
    write(path, "Cargo.lock", asset("Cargo.lock"))?;
    write(path, ".gitignore", "/target\n")?;
    write(path, "rust-toolchain.toml", asset("rust-toolchain.toml"))?;
    let mut config = asset(".cargo/config.toml").to_owned();
    if matches!(kind, Kind::Project(_)) {
        for (scope, target) in [(Scope::Kernel, AARCH64.kernel), (Scope::User, AARCH64.user)] {
            let flags = board.core.rustflags(scope);
            writeln!(config, "\n[target.{}]\nrustflags = {flags:?}", target.triple).unwrap();
        }
    }
    write(path, ".cargo/config.toml", &config)?;
    write(
        path,
        "kernel/Cargo.toml",
        &member(
            "kernel",
            "moa_time.workspace = true\n\nmoana.workspace = true",
            "moalinker.workspace = true",
        ),
    )?;
    write(path, "kernel/src/main.rs", KERNEL)?;
    write(path, "kernel/build.rs", KERNEL_BUILD)?;
    write(path, "kernel/board.rs", &board.kernel_source(None))?;
    write(
        path,
        "loader/Cargo.toml",
        &member(
            "loader",
            "moana_ldr.workspace = true",
            "moalinker_ldr.workspace = true\nmoaqemu.workspace = true",
        ),
    )?;
    write(path, "loader/src/main.rs", LOADER)?;
    write(path, "loader/build.rs", LOADER_BUILD)?;
    write(path, "loader/board.rs", &board.loader_source(None, 0))?;
    match kind {
        Kind::Examples(target) => examples(path, target)?,
        Kind::Project(target) => project(path, target)?,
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

fn copy_tree(
    root: &Path,
    source: &str,
    dest: &str,
    edit: Option<(&str, &str, &str)>,
) -> io::Result<()> {
    for (path, text) in FILES {
        let Some(file) = path.strip_prefix(source).and_then(|tail| tail.strip_prefix('/')) else {
            continue;
        };
        let path = format!("{dest}/{file}");
        if let Some((source_file, from, to)) = edit
            && file == source_file
        {
            write(root, &path, &text.replacen(from, to, 1))?;
        } else {
            write(root, &path, text)?;
        }
    }
    Ok(())
}

fn member(name: &str, deps: &str, build: &str) -> String {
    format!(
        "[package]\nname = {name:?}\nversion.workspace = true\nedition.workspace = true\npublish = false\n\n[dependencies]\n{deps}\n\n[build-dependencies]\n{build}\n\n[lints]\nworkspace = true\n"
    )
}

fn examples(root: &Path, target: Option<TargetId>) -> io::Result<()> {
    copy_tree(root, "examples/qruntime", "crates/qruntime", None)?;
    copy_tree(root, "examples/qsupport", "crates/qsupport", None)?;
    copy_tree(
        root,
        "examples/qexample",
        "user",
        Some(("Cargo.toml", "name = \"qexample\"", "name = \"user\"")),
    )?;
    write(
        root,
        "xtask/Cargo.toml",
        "[package]\nname = \"xtask\"\nversion.workspace = true\nedition.workspace = true\npublish = false\n\n[dependencies]\nmoa_align.workspace = true\nmoa_sizes.workspace = true\n\nmoaqemu.workspace = true\nmoatargets.workspace = true\n\nclap.workspace = true\nserde_json.workspace = true\n\n[lints]\nworkspace = true\n",
    )?;
    write(root, "xtask/src/main.rs", EXAMPLE_XTASK)?;
    write(root, "xtask/src/package.rs", PACKAGE)?;
    write(root, "xtask/src/board.rs", include_str!("board.rs"))?;
    write(root, "xtask/src/cargo.rs", asset("tools/xtask/src/cargo.rs"))?;

    let mut catalog = String::from("//! 来自示例入口注释的目录。\n\n");
    let selection =
        target.map_or_else(|| "None".to_owned(), |target| format!("Some({:?})", target.name()));
    writeln!(catalog, "pub(crate) const TARGET: Option<&str> = {selection};\n").unwrap();
    catalog.push_str("pub(crate) const EXAMPLES: &[(&str, &str)] = &[\n");
    for (name, description) in EXAMPLES {
        writeln!(catalog, "    ({name:?}, {description:?}),").unwrap();
    }
    catalog.push_str("];\n");
    write(root, "xtask/src/catalog.rs", &catalog)?;
    write(root, "README.md", include_str!("../templates/examples.md"))
}

fn project(root: &Path, target: TargetId) -> io::Result<()> {
    write(root, "rustfmt.toml", asset("rustfmt.toml"))?;
    write(root, "clippy.toml", asset("clippy.toml"))?;
    copy_tree(
        root,
        "tools/xtask",
        "xtask",
        Some(("src/config.rs", r#"&["macros", "tools"]"#, r#"&["xtask"]"#)),
    )?;
    write(
        root,
        "user/Cargo.toml",
        &member("user", "moana_std.workspace = true", "moalinker_std.workspace = true"),
    )?;
    write(root, "user/build.rs", asset("examples/qexample/build.rs"))?;
    write(root, "user/src/main.rs", USER)?;
    write(
        root,
        "README.md",
        &include_str!("../templates/project.md").replace("@TARGET@", target.name()),
    )
}

fn workspace(kind: Kind, local: Option<&Path>) -> io::Result<String> {
    let root = asset("Cargo.toml");
    let package = root
        .split_once("[workspace.package]\n")
        .unwrap()
        .1
        .split_once("[workspace.dependencies]\n")
        .unwrap()
        .0;
    let lints = root.split_once("[workspace.lints.rust]\n").unwrap().1;
    let members = match kind {
        Kind::Examples(_) => "[\"crates/*\", \"loader\", \"kernel\", \"user\", \"xtask\"]",
        Kind::Project(_) => "[\"loader\", \"kernel\", \"user\", \"xtask\"]",
    };
    let mut result = format!(
        "cargo-features = [\"trim-paths\"]\n\n[workspace]\nresolver = \"3\"\nmembers = {members}\n\n[workspace.package]\n{package}[workspace.dependencies]\n"
    );
    dependencies(&mut result, local)?;
    if matches!(kind, Kind::Examples(_)) {
        result.push_str("\nqruntime = { path = \"crates/qruntime\", default-features = false }\nqsupport = { path = \"crates/qsupport\", default-features = false }\n");
    }
    writeln!(result, "\n[workspace.lints.rust]\n{}", lints.trim_end()).unwrap();
    let p = AARCH64.release;
    writeln!(result,
        "\n[profile.release]\nopt-level = {}\ndebug = {}\nsplit-debuginfo = {:?}\nstrip = {:?}\ndebug-assertions = {}\noverflow-checks = {}\npanic = {:?}\nlto = {:?}\nincremental = {}\ncodegen-units = {}\ntrim-paths = {:?}",
        p.opt_level, p.debug, p.split_debuginfo, p.strip, p.debug_assertions, p.overflow_checks,
        p.panic, p.lto, p.incremental, p.codegen_units, p.trim_paths
    ).unwrap();
    Ok(result)
}

fn dependencies(result: &mut String, local: Option<&Path>) -> io::Result<()> {
    let version = env!("CARGO_PKG_VERSION");
    for (name, path) in [
        ("moa_align", "crates/moa_align"),
        ("moa_sizes", "crates/moa_sizes"),
        ("moa_time", "crates/moa_time"),
        ("moana", "moana"),
        ("moana_ldr", "moana_ldr"),
        ("moana_std", "moana_std"),
        ("moalinker", "tools/moalinker"),
        ("moalinker_ldr", "tools/moalinker_ldr"),
        ("moalinker_std", "tools/moalinker_std"),
        ("moaqemu", "tools/moaqemu"),
        ("moatargets", "tools/moatargets"),
        ("moaterm", "tools/moaterm"),
    ] {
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
    let root = asset("Cargo.toml");
    for name in ["clap", "serde", "serde_json"] {
        let prefix = format!("{name} = ");
        let line = root.lines().find(|line| line.starts_with(&prefix)).unwrap();
        writeln!(result, "{line}").unwrap();
    }
    Ok(())
}
