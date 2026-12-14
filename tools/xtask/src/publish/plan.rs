//! 计算发布顺序并验证 Cargo 生成的归档。

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Error};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use moaterm::{Step, StepOutput};
use tempfile::{Builder, TempDir};

use super::registry;
use crate::cargo;
use crate::cli::PublishArgs;
use crate::error::Result;
use crate::workspace::{Package, Workspace};

const FINAL_PACKAGE: &str = "cargo-moana";

#[derive(Clone)]
struct Crate {
    name: String,
    version: String,
}

impl Crate {
    fn stem(&self) -> String {
        format!("{}-{}", self.name, self.version)
    }
}

struct Artifacts {
    root: PathBuf,
    temp: TempDir,
}

impl Artifacts {
    fn cargo(&self, subcommand: &str) -> Command {
        let mut cmd = cargo::command();
        // 镜像可能还没有刚发布的依赖，也会绕过 Cargo 为批量 dry run 注入的临时索引。
        // 发布相关命令直接使用官方 sparse index，保留用户的认证和 HTTP 配置。
        cmd.current_dir(&self.root).arg(subcommand).args([
            "--config",
            r#"registries.crates-io.protocol="sparse""#,
            "--config",
            r#"source.crates-io.replace-with="moana-publish-crates-io""#,
            "--config",
            r#"registries.moana-publish-crates-io.index="sparse+https://index.crates.io/""#,
        ]);
        cmd
    }

    fn packaging(&self, subcommand: &str) -> io::Result<Command> {
        let mut cmd = self.cargo(subcommand);
        let dir =
            self.temp.path().to_str().ok_or_else(|| Error::other("non-UTF-8 scratch path"))?;
        cmd.args(["--registry", "crates-io", "--no-verify", "--target-dir", dir])
            .args(["--config", &format!("build.build-dir={}", toml_string(dir))]);
        Ok(cmd)
    }

    fn archive_dir(&self, pkg: &Crate) -> PathBuf {
        self.temp.path().join(pkg.stem())
    }

    fn unpack(&self, output: &mut StepOutput<'_>, pkg: &Crate, dry_run: bool) -> io::Result<()> {
        let mut dir = self.temp.path().join("package");
        // publish --dry-run 保留待上传的归档，cargo package 则复制到 package/。
        if dry_run {
            dir.push("tmp-crate");
        }
        let mut tar = Command::new("tar");
        tar.current_dir(self.temp.path()).arg("-xf").arg(dir.join(format!("{}.crate", pkg.stem())));
        output.run(&mut tar)
    }

    fn verify(&self, pkg: &Crate, dry_run: bool) -> Command {
        let mut cmd = self.cargo("build");
        cmd.args(["--release", "--manifest-path"])
            .arg(self.archive_dir(pkg).join("Cargo.toml"))
            .arg("--target-dir")
            .arg(self.temp.path().join("verify"));
        if dry_run {
            cmd.arg("--config").arg(self.temp.path().join("patches.toml"));
        } else {
            cmd.arg("--locked");
        }
        cmd
    }

    fn dry_run(&self, output: &mut StepOutput<'_>, crates: &[Crate]) -> io::Result<()> {
        let mut cmd = self.packaging("publish")?;
        cmd.args(["--dry-run", "--allow-dirty"]);
        for pkg in crates {
            cmd.args(["--package", &pkg.name]);
        }
        output.run(&mut cmd)?;

        // 模拟新版本已可用。用解包后的依赖源码检查归档所含文件，
        // 避免工作区原始源码掩盖漏打包的文件。
        let mut patches = String::from("[patch.crates-io]\n");
        for pkg in crates {
            self.unpack(output, pkg, true)?;
            let path = self.archive_dir(pkg);
            let path = path.to_str().ok_or_else(|| Error::other("non-UTF-8 archive path"))?;
            writeln!(patches, "{} = {{ path = {} }}", pkg.name, toml_string(path))
                .expect("writing to a String cannot fail");
        }
        fs::write(self.temp.path().join("patches.toml"), patches)
    }

    fn publish(&self, output: &mut StepOutput<'_>, pkg: &Crate, wait: bool) -> io::Result<()> {
        output.message("Checking crates.io index")?;
        if registry::already_published(&pkg.name, &pkg.version)? {
            return output.message("Already published");
        }

        let mut package = self.packaging("package")?;
        package.args(["--package", &pkg.name]);
        output.run(&mut package)?;
        self.unpack(output, pkg, false)?;
        // Cargo 的内置归档验证固定使用 dev，这里从实际归档以 release 编译。
        output.run(&mut self.verify(pkg, false))?;

        let mut publish = self.packaging("publish")?;
        publish.args([
            "--package",
            &pkg.name,
            "--color",
            "never",
            "-Zpublish-timeout",
            "--config",
            "publish.timeout=0",
        ]);
        registry::upload(output, &mut publish, &pkg.name, &pkg.version, wait)
    }
}

/// 发布依赖在前，用户安装入口最后。相同输入总是得到相同顺序。
pub(crate) fn steps(ws: &Workspace, args: PublishArgs) -> Result<Vec<Step>> {
    let crates = order(&ws.packages)?;
    if crates.is_empty() {
        return Ok(Vec::new());
    }
    let artifacts = Arc::new(Artifacts {
        root: ws.root.clone(),
        temp: Builder::new().prefix("moana-publish-").tempdir()?,
    });
    let mut steps = Vec::new();
    if args.dry_run {
        let artifacts = Arc::clone(&artifacts);
        let crates = crates.clone();
        steps.push(Step::action_with_output("package", "crates.io", move |output| {
            artifacts.dry_run(output, &crates)
        }));
    }
    for pkg in crates {
        let artifacts = Arc::clone(&artifacts);
        let group = if args.dry_run { "verify" } else { "publish" };
        let name = pkg.name.clone();
        steps.push(
            Step::action_with_output(group, pkg.version.clone(), move |output| {
                if args.dry_run {
                    output.run(&mut artifacts.verify(&pkg, true))
                } else {
                    artifacts.publish(output, &pkg, args.wait)
                }
            })
            .with_scope(name),
        );
    }
    Ok(steps)
}

fn order(packages: &[Package]) -> io::Result<Vec<Crate>> {
    let publishable: BTreeMap<_, _> = packages
        .iter()
        .filter(|pkg| {
            pkg.publish
                .as_ref()
                .is_none_or(|registries| registries.iter().any(|r| r == "crates-io"))
        })
        .map(|pkg| (pkg.name.as_str(), pkg))
        .collect();
    let mut pending = BTreeMap::new();
    for (&name, pkg) in &publishable {
        let deps: HashSet<_> = pkg
            .dependencies
            .iter()
            .filter(|dep| dep.kind.as_deref() != Some("dev") || dep.req != "*")
            .filter(|dep| dep.registry.as_deref().is_none_or(registry::is_crates_io))
            .filter_map(|dep| {
                let local = publishable.get(dep.name.as_str())?;
                let path = dep.path.as_deref()?;
                (name != dep.name && local.manifest_path.parent() == Some(path))
                    .then_some(local.name.as_str())
            })
            .collect();
        if deps.contains(FINAL_PACKAGE) {
            return Err(Error::other(format!(
                "{name} depends on {FINAL_PACKAGE}, which publishes last"
            )));
        }
        pending.insert(name, deps);
    }

    let mut order = Vec::with_capacity(pending.len());
    let mut published = HashSet::new();
    while !pending.is_empty() {
        let ready = pending.iter().find_map(|(&name, deps)| {
            let can_publish =
                deps.is_subset(&published) && (name != FINAL_PACKAGE || pending.len() == 1);
            can_publish.then_some(name)
        });
        let name = ready.ok_or_else(|| {
            Error::other(format!(
                "cyclic publish dependencies among {}",
                pending.keys().copied().collect::<Vec<_>>().join(", ")
            ))
        })?;
        pending.remove(name);
        published.insert(name);
        order.push(Crate { name: name.to_owned(), version: publishable[name].version.clone() });
    }
    Ok(order)
}

/// 路径写入 Cargo 配置时使用 TOML 基本字符串。常用转义与 JSON 相同。
fn toml_string(value: &str) -> String {
    serde_json::to_string(value).expect("serializing a string cannot fail")
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::order;
    use crate::workspace::{Dependency, Package};

    #[test]
    fn publish_order_uses_local_build_dependencies_and_keeps_cli_last() {
        let package = |name: &str, publish, dependencies| Package {
            name: name.to_owned(),
            version: "0.9.0".to_owned(),
            manifest_path: PathBuf::from(name).join("Cargo.toml"),
            publish,
            dependencies,
        };
        let packages = [
            package("app", None, vec![Dependency {
                name: "base".to_owned(),
                path: Some(PathBuf::from("base")),
                kind: Some("build".to_owned()),
                registry: None,
                req: "^0.9".to_owned(),
            }]),
            package("private", Some(Vec::new()), Vec::new()),
            package("other-registry", Some(vec!["other".to_owned()]), Vec::new()),
            package("cargo-moana", None, Vec::new()),
            package("base", Some(vec!["crates-io".to_owned()]), Vec::new()),
        ];
        let order = order(&packages).unwrap();
        assert!(order.iter().map(|pkg| pkg.name.as_str()).eq(["base", "app", "cargo-moana"]));
    }
}
