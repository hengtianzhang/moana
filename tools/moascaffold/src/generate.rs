//! Create an independent workspace from repository source code and target configuration.

use std::env;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Error, ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;

use moaqemu::Qemu;
use moatargets::{BuildConfig, CorePlan, Scope, TargetId};

use crate::assets::Assets;
use crate::board::{Board, PROJECT_APP_RAM};
use crate::example::{self, BuildTarget, ExampleConfig, ExampleGroup, ExampleTarget};
use crate::{cargo, catalog, package};

const KERNEL: &str = include_str!("../templates/kernel.rs");
const KERNEL_BUILD: &str = include_str!("../templates/kernel_build.rs");
const LOADER: &str = include_str!("../templates/loader.rs");
const LOADER_BUILD: &str = include_str!("../templates/loader_build.rs");
const USER: &str = include_str!("../templates/user.rs");
const EXAMPLE_XTASK: &str = include_str!("../templates/run.rs");
const EXAMPLE_RUNNER: &str = include_str!("../templates/example.rs");
const PACKAGE: &str = include_str!("../templates/package.rs");
const PROJECT_XTASK: &str = include_str!("../templates/verify.rs");
const CARGO_CONFIG: &str = include_str!("../templates/cargo.config.toml");
const CARGO_SUPPORT: &str = include_str!("../templates/cargo.rs");

/// The generated workspace type and its default target.
#[derive(Clone, Copy, Debug)]
pub enum Kind {
    /// Example project that can switch between QEMU targets.
    Examples(TargetId),
    /// A regular project bound to a specified target.
    Project(TargetId),
}

impl Kind {
    const fn target(self) -> TargetId {
        match self {
            Self::Examples(target) | Self::Project(target) => target,
        }
    }
}

/// Generate a standalone Moana workspace.
///
/// Only example projects include `example_assets`. Paths are relative to the
/// generated workspace root.
///
/// # Errors
///
/// Returns an error for an invalid target or local checkout, a nonempty output directory, or a
/// failure to write files, format code, or initialize Git.
pub fn create(
    path: &Path,
    kind: Kind,
    local: Option<&Path>,
    git: bool,
    assets: &Assets<'_>,
    example_assets: &[(&str, &[u8])],
) -> io::Result<()> {
    let target = kind.target();
    if matches!(kind, Kind::Examples(_)) && Qemu::for_target(target).is_none() {
        return Err(Error::other(format!("{} is not a QEMU example target", target.name())));
    }
    let board = Board::new(target)?;
    let local = local.map(Path::canonicalize).transpose()?;
    let build = &board.spec.build;
    let manifest = workspace(kind, build, local.as_deref(), assets)?;
    let catalog =
        if matches!(kind, Kind::Examples(_)) { catalog::read(assets)? } else { Vec::new() };
    init_directory(path)?;
    if git {
        init_git(path)?;
    }
    let output = Output { root: path, refresh: false };
    write_workspace(&output, kind, &board, &manifest, assets, &catalog)?;
    if matches!(kind, Kind::Examples(_)) {
        for &(name, bytes) in example_assets {
            output.write_bytes(name, bytes)?;
        }
    }
    format_workspace(path)?;
    println!("Created workspace at {}", path.display());
    Ok(())
}

pub(crate) fn refresh_examples(
    repo: &Path,
    target_dir: &Path,
    requested: Option<TargetId>,
    assets: &Assets<'_>,
    catalog: &[ExampleGroup],
) -> io::Result<PathBuf> {
    let default = TargetId::QemuVirtCortexA53Up;
    let board = Board::new(requested.unwrap_or(default))?;
    let mut layout = DefaultHasher::new();
    for (file, _) in assets.files().filter(|(file, _)| *file != "workspace.toml") {
        file.hash(&mut layout);
    }
    for id in buildable_example_targets() {
        id.name().hash(&mut layout);
    }
    // Use the new workspace path when renaming or deleting files. Reuse the original path and Cargo
    // cache when updating file content.
    let root = target_dir.join("moana/examples").join(format!("{:016x}", layout.finish()));
    let kind = Kind::Examples(default);
    let manifest = workspace(kind, &board.spec.build, Some(repo), assets)?;
    let output = Output { root: &root, refresh: true };
    write_workspace(&output, kind, &board, &manifest, assets, catalog)?;
    Ok(root)
}

fn buildable_example_targets() -> impl Iterator<Item = TargetId> {
    example::targets().filter(|&id| id.spec().unimplemented_capabilities().next().is_none())
}

fn write_workspace(
    output: &Output<'_>,
    kind: Kind,
    board: &Board,
    manifest: &str,
    assets: &Assets<'_>,
    catalog: &[ExampleGroup],
) -> io::Result<()> {
    output.write("Cargo.toml", manifest)?;
    output.write(".gitignore", "/target\n")?;
    for file in [".editorconfig", ".gitattributes", "rust-toolchain.toml", "rustfmt.toml"] {
        output.write(file, assets.get(file)?)?;
    }
    output.write(".cargo/config.toml", CARGO_CONFIG)?;
    let is_example = matches!(kind, Kind::Examples(_));
    output.write(
        "kernel/Cargo.toml",
        &member("kernel", "moana.workspace = true", "moalinker.workspace = true"),
    )?;
    output.write("kernel/build.rs", KERNEL_BUILD)?;
    let mut loader =
        member("loader", "moana_ldr.workspace = true", "moalinker_ldr.workspace = true");
    if is_example {
        loader.push_str("\n[features]\n");
        for id in buildable_example_targets() {
            writeln!(loader, "board-{} = []", example::short_target(id)).unwrap();
        }
        for (name, _) in catalog.iter().flat_map(|group| &group.items) {
            writeln!(loader, "example-{name} = []").unwrap();
        }
    }
    output.write("loader/Cargo.toml", &loader)?;
    output.write(
        "loader/build.rs",
        &format!("{LOADER_BUILD}\nconst LOAD_ADDRESS: u64 = {:#x};\n", board.load_address()),
    )?;
    match kind {
        Kind::Examples(target) => examples(output, target, assets, catalog),
        Kind::Project(_) => project(output, board, assets),
    }
}

fn format_workspace(path: &Path) -> io::Result<()> {
    // The virtual workspace formats all members by default. Adding --all also modifies local path
    // dependencies outside the project.
    // Let rustup select a toolchain based on the rust-toolchain.toml file of a new project.
    let status = Command::new("cargo")
        .current_dir(path)
        .env_remove("RUSTUP_TOOLCHAIN")
        .arg("fmt")
        .status()
        .map_err(|error| Error::other(format!("start cargo fmt in {}: {error}", path.display())))?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::other(format!("cargo fmt in {} exited with {status}", path.display())))
    }
}

fn init_directory(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)?;
    if path.read_dir()?.next().transpose()?.is_some() {
        return Err(Error::new(
            ErrorKind::AlreadyExists,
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
        .map_err(|error| Error::other(format!("start git init (use --no-git to skip): {error}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::other(format!("git init in {} exited with {status}", path.display())))
    }
}

struct Output<'a> {
    root: &'a Path,
    refresh: bool,
}

impl Output<'_> {
    fn write(&self, file: &str, content: &str) -> io::Result<()> {
        self.write_bytes(file, content.as_bytes())
    }

    fn write_bytes(&self, file: &str, bytes: &[u8]) -> io::Result<()> {
        let path = self.root.join(file);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        if self.refresh {
            package::write_if_changed(&path, bytes)
        } else {
            File::create_new(path)?.write_all(bytes)
        }
    }
}

fn copy_tree(output: &Output<'_>, assets: &Assets<'_>, source: &str, dest: &str) -> io::Result<()> {
    for (path, text) in assets.files() {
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
            output.write(&path, &manifest)?;
        } else {
            output.write(&path, text)?;
        }
    }
    Ok(())
}

fn member(name: &str, deps: &str, build: &str) -> String {
    format!(
        "[package]\nname = {name:?}\nversion.workspace = true\nedition.workspace = true\nlicense.workspace = true\nrust-version.workspace = true\npublish.workspace = true\nbuild = \"build.rs\"\n\n[dependencies]\n{deps}\n\n[build-dependencies]\n{build}\n\n[lints]\nworkspace = true\n"
    )
}

fn xtask(output: &Output<'_>, examples: bool) -> io::Result<()> {
    let (entry, tools, serde) = if examples {
        (
            EXAMPLE_XTASK,
            "moaqemu.workspace = true\nmoatargets.workspace = true\nmoaterm.workspace = true",
            "serde.workspace = true\n",
        )
    } else {
        (PROJECT_XTASK, "moaterm.workspace = true", "")
    };
    let manifest = format!(
        "[package]\nname = \"xtask\"\nversion.workspace = true\nedition.workspace = true\nlicense.workspace = true\nrust-version.workspace = true\npublish.workspace = true\n\n[dependencies]\nmoa_align.workspace = true\n\n{tools}\n\nclap.workspace = true\n{serde}serde_json.workspace = true\n\n[lints]\nworkspace = true\n"
    );
    output.write("xtask/Cargo.toml", &manifest)?;
    output.write("xtask/src/main.rs", entry)?;
    output.write("xtask/src/cargo.rs", CARGO_SUPPORT)?;
    output.write("xtask/src/package.rs", PACKAGE)
}

fn examples(
    output: &Output<'_>,
    target: TargetId,
    assets: &Assets<'_>,
    catalog: &[ExampleGroup],
) -> io::Result<()> {
    copy_tree(output, assets, "examples/qruntime", "crates/qruntime")?;
    copy_tree(output, assets, "examples/qsupport", "crates/qsupport")?;
    copy_tree(output, assets, "examples/qexample", "user")?;
    xtask(output, true)?;
    output.write("xtask/src/example.rs", EXAMPLE_RUNNER)?;
    output.write("xtask/catalog.json", &serde_json::to_string_pretty(catalog)?)?;
    example_images(output, target)?;
    output.write("README.md", include_str!("../templates/examples.md"))
}

fn example_images(output: &Output<'_>, default: TargetId) -> io::Result<()> {
    let mut targets = Vec::new();
    for id in buildable_example_targets() {
        let board = Board::new(id)?;
        let qemu = Qemu::for_target(id).ok_or_else(|| Error::other("expected QEMU target"))?;
        let [core] = board.cores.as_slice() else {
            return Err(Error::other("expected one QEMU core group"));
        };
        let name = example::short_target(id);
        let target = ExampleTarget {
            name: name.to_owned(),
            cpus: qemu.cpus.default,
            executable: qemu.executable.to_owned(),
            qemu_args: qemu
                .args(qemu.cpus.default, &qemu.memory_mib.default.to_string())
                .map_err(Error::other)?,
            pcie_msi: board.pcie_msi(),
            kernel: kernel_target(output, core, &format!("{name}-kernel"))?,
            loader: loader_target(output, &board, name)?,
            user: user_target(output, &board, name)?,
        };
        output.write(
            &format!("kernel/src/bin/{}.rs", target.binary("kernel")),
            &format!("{KERNEL}\n{}", board.kernel_source(core, true)),
        )?;
        output.write(
            &format!("loader/src/bin/{}.rs", target.binary("loader")),
            &format!("{LOADER}\n{}", board.loader_source(true)),
        )?;
        targets.push(target);
    }
    let config =
        ExampleConfig { default_target: example::short_target(default).to_owned(), targets };
    output.write("xtask/targets.json", &serde_json::to_string_pretty(&config)?)
}

fn kernel_target(output: &Output<'_>, core: &CorePlan, name: &str) -> io::Result<BuildTarget> {
    image_target(
        output,
        name,
        core.target().build.kernel.triple,
        core.rustflags(Scope::Kernel),
        &core.target_spec_features(Scope::Kernel),
    )
}

fn loader_target(output: &Output<'_>, board: &Board, name: &str) -> io::Result<BuildTarget> {
    image_target(
        output,
        &format!("{name}-loader"),
        board.loader.target_triple(),
        board.loader.rustflags(),
        &board.loader.target_spec_features(),
    )
}

fn user_target(output: &Output<'_>, board: &Board, name: &str) -> io::Result<BuildTarget> {
    image_target(
        output,
        &format!("{name}-user"),
        board.spec.build.user.triple,
        &board.user.rustflags,
        &board.user.target_spec_features,
    )
}

fn image_target(
    output: &Output<'_>,
    name: &str,
    triple: &str,
    flags: &[String],
    spec_features: &[&str],
) -> io::Result<BuildTarget> {
    let target = if spec_features.is_empty() {
        triple.to_owned()
    } else {
        let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        // The parent Cargo process's toolchain environment takes precedence over the generated
        // project's rust-toolchain.toml.
        let result = Command::new(rustc)
            .current_dir(output.root)
            .env_remove("RUSTUP_TOOLCHAIN")
            .args(["-Zunstable-options", "--print", "target-spec-json", "--target", triple])
            .output()?;
        if !result.status.success() {
            return Err(Error::other(String::from_utf8_lossy(&result.stderr).into_owned()));
        }

        let mut spec: serde_json::Map<String, serde_json::Value> =
            serde_json::from_slice(&result.stdout)?;
        let baseline = spec.get("features").and_then(serde_json::Value::as_str).unwrap_or("");
        let features = baseline.split(',').filter(|feature| !feature.is_empty());
        let features = features.chain(spec_features.iter().copied()).collect::<Vec<_>>();
        spec.insert("features".to_owned(), features.join(",").into());
        let target = format!("xtask/targets/{name}.json");
        output.write(&target, &serde_json::to_string_pretty(&spec)?)?;
        target
    };
    Ok(BuildTarget { target, flags: flags.to_vec() })
}

fn project(output: &Output<'_>, board: &Board, assets: &Assets<'_>) -> io::Result<()> {
    output.write("clippy.toml", assets.get("clippy.toml")?)?;
    xtask(output, false)?;
    let mut kernels = Vec::with_capacity(board.cores.len());
    let mut kernel_sources = Vec::with_capacity(board.cores.len());
    for (index, core) in board.cores.iter().enumerate() {
        let model = core.core_group().model;
        let (bin, path) = if board.cores.len() == 1 {
            ("kernel".to_owned(), "kernel/src/main.rs".to_owned())
        } else {
            let model_name = model.to_string();
            let suffix = model_name.strip_prefix("cortex-").unwrap_or(&model_name);
            let group =
                if board.cores.iter().filter(|other| other.core_group().model == model).count() > 1
                {
                    format!("{suffix}-{index}")
                } else {
                    suffix.to_owned()
                };
            let bin = format!("kernel-{group}");
            let path = format!("kernel/src/bin/{bin}.rs");
            (bin, path)
        };
        let target = kernel_target(output, core, &format!("{}-{bin}", board.spec.name))?;
        output.write(&path, &format!("{KERNEL}\n{}", board.kernel_source(core, false)))?;
        kernels.push((bin, target));
        kernel_sources.push(path);
    }
    output.write("loader/src/main.rs", &format!("{LOADER}\n{}", board.loader_source(false)))?;
    let loader = loader_target(output, board, board.spec.name)?;
    let user = user_target(output, board, board.spec.name)?;
    output.write("xtask/src/targets.rs", &target_source(board, &kernels, &loader, &user))?;
    for name in ["root", "apps"] {
        output.write(
            &format!("user/{name}/Cargo.toml"),
            &member(name, "moana_std.workspace = true", "moalinker_std.workspace = true"),
        )?;
        output
            .write(&format!("user/{name}/build.rs"), assets.get("examples/qexample/build.rs")?)?;
    }
    for entry in ["user/root/src/main.rs", "user/apps/src/bin/app1.rs", "user/apps/src/bin/app2.rs"]
    {
        output.write(entry, USER)?;
    }
    let kernel_sources =
        kernel_sources.iter().map(|path| format!("- `{path}`")).collect::<Vec<_>>().join("\n");
    let readme = include_str!("../templates/project.md")
        .replace("@TARGET@", board.spec.name)
        .replace("@LOADER_TARGET@", cargo::target_name(&loader.target))
        .replace("@KERNEL_SOURCES@", &kernel_sources)
        .replace(
            "@BOARD_NOTES@",
            if board.spec.name == TargetId::Rk3399.name() {
                include_str!("../templates/rk3399.md")
            } else {
                ""
            },
        );
    output.write("README.md", &readme)
}

fn target_source(
    board: &Board,
    kernels: &[(String, BuildTarget)],
    loader: &BuildTarget,
    user: &BuildTarget,
) -> String {
    let mut source = String::from(
        "//! Build plan for this board.\n\npub(crate) struct KernelTarget {\n    pub(crate) bin: &'static str,\n    pub(crate) target: &'static str,\n    pub(crate) flags: &'static [&'static str],\n}\n\npub(crate) const KERNELS: &[KernelTarget] = &[\n",
    );
    for (bin, BuildTarget { target, flags }) in kernels {
        writeln!(
            source,
            "    KernelTarget {{ bin: {bin:?}, target: {target:?}, flags: &{flags:?} }},"
        )
        .unwrap();
    }
    source.push_str("];\n");
    for (name, BuildTarget { target, flags }) in [("LOADER", loader), ("USER", user)] {
        writeln!(source, "\npub(crate) const {name}_TARGET: &str = {target:?};").unwrap();
        writeln!(source, "pub(crate) const {name}_RUSTFLAGS: &[&str] = &[").unwrap();
        for flag in flags {
            writeln!(source, "    {flag:?},").unwrap();
        }
        source.push_str("];\n");
    }
    let cpu_groups = board.spec.cpus.iter().map(|cpu| cpu.core_group).collect::<Vec<_>>();
    writeln!(source, "\npub(crate) const CPU_GROUPS: &[usize] = &{cpu_groups:?};").unwrap();
    writeln!(source, "\npub(crate) const APP_PACKAGE_LIMIT: u64 = {PROJECT_APP_RAM};").unwrap();
    source
}

fn workspace(
    kind: Kind,
    build: &BuildConfig,
    local: Option<&Path>,
    assets: &Assets<'_>,
) -> io::Result<String> {
    let members = match kind {
        Kind::Examples(_) => "[\"crates/*\", \"kernel\", \"loader\", \"user\", \"xtask\"]",
        Kind::Project(_) => "[\"kernel\", \"loader\", \"user/root\", \"user/apps\", \"xtask\"]",
    };
    let mut result = format!(
        "[workspace]\nresolver = \"3\"\nmembers = {members}\n\n[workspace.package]\nversion = \"0.1.0\"\nedition = \"2024\"\nlicense = {:?}\nrust-version = {:?}\npublish = false\n\n[workspace.dependencies]\n",
        env!("CARGO_PKG_LICENSE"),
        env!("CARGO_PKG_RUST_VERSION"),
    );
    dependencies(&mut result, kind, local)?;
    let lints = workspace_lints(assets.get("workspace.toml")?);
    writeln!(result, "\n{}", lints.trim()).unwrap();
    let p = &build.release;
    writeln!(result,
        "\n[profile.release]\nopt-level = {}\ndebug = {}\nsplit-debuginfo = {:?}\nstrip = {:?}\ndebug-assertions = {}\noverflow-checks = {}\npanic = {:?}\nlto = {:?}\nincremental = {}\ncodegen-units = {}\ntrim-paths = {:?}",
        p.opt_level, p.debug, p.split_debuginfo, p.strip, p.debug_assertions, p.overflow_checks,
        p.panic, p.lto, p.incremental, p.codegen_units, p.trim_paths
    ).unwrap();
    Ok(result)
}

fn workspace_lints(manifest: &str) -> String {
    let mut lints = String::new();
    let mut in_lints = false;
    for line in manifest.split_inclusive('\n') {
        let header = line.trim_start();
        if header.starts_with('[') {
            in_lints = header.starts_with("[workspace.lints.");
        }
        if in_lints {
            lints.push_str(line);
        }
    }
    lints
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
        "\n# Third-party dependencies (std)\nclap = { version = \"4\", features = [\"derive\"] }\n",
    );
    if matches!(kind, Kind::Examples(_)) {
        result.push_str("serde = { version = \"1.0\", features = [\"derive\"] }\n");
    }
    result.push_str("serde_json = \"1.0\"\n");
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
                return Err(Error::new(
                    ErrorKind::NotFound,
                    format!("missing package {name} in {}", root.display()),
                ));
            }
            let text = path.to_str().ok_or_else(|| Error::other("local path must be UTF-8"))?;
            let escaped = serde_json::to_string(text).map_err(Error::other)?;
            writeln!(result, "{name} = {{ path = {escaped}, default-features = false }}").unwrap();
        } else {
            writeln!(result, "{name} = {{ version = {version:?}, default-features = false }}")
                .unwrap();
        }
    }
    Ok(())
}
