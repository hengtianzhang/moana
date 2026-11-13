//! 按顺序执行步骤：首个失败即停止，其余计为跳过。

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Instant;
use std::{fs, io};

use console::measure_text_width;

use crate::capture::capture;
use crate::display::{Display, Failure, StepResult};
use crate::summary::Reason;

/// 一个步骤：一条子进程命令，按“分组 + 目标”展示，例如 `build` + `host`。
#[derive(Debug)]
pub struct Step {
    group: String,
    target: String,
    command: Command,
}

impl Step {
    /// 创建步骤；分组和目标同时用于终端展示和日志文件名。
    pub fn new(group: impl Into<String>, target: impl Into<String>, command: Command) -> Self {
        Self { group: group.into(), target: target.into(), command }
    }
}

/// 一次运行的结果计数。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// 成功的步骤数。
    pub passed: usize,
    /// 失败的步骤数；首个失败即停止，因此最多为 1。
    pub failed: usize,
    /// 因前面失败而未执行的步骤数。
    pub skipped: usize,
}

impl Report {
    /// 是否全部成功；有步骤被跳过必然先有失败。
    #[must_use]
    pub const fn success(&self) -> bool {
        self.failed == 0
    }
}

/// 步骤执行器。
#[derive(Debug)]
pub struct Runner {
    title: String,
    log_dir: PathBuf,
    verbose: bool,
}

impl Runner {
    /// 创建执行器。
    ///
    /// 默认模式下每个步骤的完整输出写入 `log_dir` 下的 `<分组>-<目标>.log`，终端只显示一行进度；
    /// 详细模式下子进程直接继承终端，只保留其原始输出，不写日志、不输出汇总。
    pub fn new(title: impl Into<String>, log_dir: impl Into<PathBuf>, verbose: bool) -> Self {
        Self { title: title.into(), log_dir: log_dir.into(), verbose }
    }

    /// 按顺序执行全部步骤，首个失败即停止；默认模式最后输出汇总行。
    ///
    /// 子进程自身的失败体现在返回的 [`Report`] 中，原因已输出到终端。
    ///
    /// # Errors
    ///
    /// 创建日志目录失败时返回 I/O 错误。
    pub fn run(&self, steps: Vec<Step>) -> io::Result<Report> {
        if self.verbose {
            return Ok(sequence(steps, run_verbose));
        }
        let started = Instant::now();
        fs::create_dir_all(&self.log_dir)?;
        let width = |field: fn(&Step) -> &str| {
            steps.iter().map(|step| measure_text_width(field(step))).max().unwrap_or(0)
        };
        let display =
            Display::new(steps.len(), width(|step| &step.group), width(|step| &step.target));
        display.header(&self.title, steps.len());
        let report = sequence(steps, |step| self.run_quiet(&display, step));
        display.summary(report, started.elapsed());
        Ok(report)
    }

    /// 默认模式：输出写入日志，终端显示 spinner，结束后留下结果行。
    fn run_quiet(&self, display: &Display, step: &mut Step) -> bool {
        let log =
            self.log_dir.join(format!("{}.log", slug(&format!("{}-{}", step.group, step.target))));
        let started = Instant::now();
        let spinner = display.start(&step.group, &step.target);
        let failure = match capture(&mut step.command, &log, &spinner) {
            Ok((status, _)) if status.success() => None,
            Ok((status, summary)) => Some((status.to_string(), summary.reason())),
            Err(error) => Some((error.to_string(), Reason::default())),
        }
        .map(|(status, reason)| Failure {
            // 有可识别的诊断时不再显示退出状态；否则以它补充说明失败，例如被信号终止。
            status: reason.rank.is_none().then_some(status),
            reason,
            log: &log,
        });
        let passed = failure.is_none();
        display.finish(&spinner, &StepResult {
            group: &step.group,
            target: &step.target,
            elapsed: started.elapsed(),
            failure,
        });
        passed
    }
}

/// 按顺序执行，首个失败后其余计为跳过；步骤一律不读标准输入，避免子进程等待终端输入。
fn sequence(steps: Vec<Step>, mut run: impl FnMut(&mut Step) -> bool) -> Report {
    let mut report = Report::default();
    for mut step in steps {
        if report.failed != 0 {
            report.skipped += 1;
            continue;
        }
        step.command.stdin(Stdio::null());
        if run(&mut step) {
            report.passed += 1;
        } else {
            report.failed += 1;
        }
    }
    report
}

/// 详细模式：子进程继承终端，只保留它的原始输出。
///
/// 命令无法启动时没有任何子进程输出，此时直接写一行原因。
fn run_verbose(step: &mut Step) -> bool {
    match step.command.status() {
        Ok(status) => status.success(),
        Err(error) => {
            eprintln!("error: cannot start `{} {}`: {error}", step.group, step.target);
            false
        },
    }
}

/// 把步骤名转成文件名：字母、数字、`-`、`_`、`.` 保留，其余换成 `-`。
fn slug(label: &str) -> String {
    label
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '-' })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::slug;

    #[test]
    fn slug_replaces_separators() {
        assert_eq!(slug("build-host"), "build-host");
        assert_eq!(
            slug("clippy-aarch64-unknown-none-softfloat"),
            "clippy-aarch64-unknown-none-softfloat"
        );
        assert_eq!(slug("a/b:c d"), "a-b-c-d");
    }
}
