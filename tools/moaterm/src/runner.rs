//! 按顺序执行步骤：首个失败即停止，其余计为跳过。

use std::fs::File;
use std::io::{self, Error, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Instant;
use std::{fmt, fs};

use console::measure_text_width;
use indicatif::ProgressBar;

use crate::capture::capture;
use crate::display::{Display, Failure, StepResult};
use crate::summary::{Reason, Summary};

/// 进程内步骤的输出。默认模式写日志并更新进度，详细模式直接写终端。
#[derive(Debug, Default)]
pub struct StepOutput<'a> {
    quiet: Option<(&'a Mutex<File>, &'a ProgressBar)>,
    message: String,
    summary: Summary,
}

impl StepOutput<'_> {
    /// 显示并记录进度消息。步骤成功时保留最后一条消息。
    ///
    /// # Errors
    ///
    /// 写入日志或终端失败时返回错误。
    pub fn message(&mut self, message: &str) -> io::Result<()> {
        message.clone_into(&mut self.message);
        if let Some((log, spinner)) = self.quiet {
            writeln!(
                log.lock().map_err(|_| Error::other("log file lock is poisoned"))?,
                "{message}"
            )?;
            spinner.set_message(self.message.clone());
        } else {
            writeln!(io::stderr(), "{message}")?;
        }
        Ok(())
    }

    /// 执行子命令并实时转发输出。子命令失败时结束当前操作。
    ///
    /// # Errors
    ///
    /// 子命令失败、无法启动或无法记录输出时返回错误。
    pub fn run(&mut self, command: &mut Command) -> io::Result<()> {
        self.summary = Summary::default();
        command.stdin(Stdio::null());
        let status = if let Some((log, spinner)) = self.quiet {
            let (status, summary) = capture(command, log, spinner)?;
            if !status.success() {
                self.summary = summary;
            }
            status
        } else {
            command.status()?
        };
        if status.success() { Ok(()) } else { Err(Error::other(status.to_string())) }
    }

    /// 记录已有子进程输出，供需要根据退出状态决定后续操作的步骤使用。
    ///
    /// # Errors
    ///
    /// 写入日志或终端失败时返回错误。
    pub fn record(&mut self, stdout: &[u8], stderr: &[u8]) -> io::Result<()> {
        self.summary = Summary::default();
        self.write_output(&mut io::stdout(), stdout)?;
        self.write_output(&mut io::stderr(), stderr)?;
        Ok(())
    }

    fn write_output(&mut self, terminal: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
        if let Some((log, spinner)) = self.quiet {
            log.lock().map_err(|_| Error::other("log file lock is poisoned"))?.write_all(bytes)?;
            for line in String::from_utf8_lossy(bytes).lines() {
                if let Some(latest) = self.summary.line(line) {
                    spinner.set_message(latest.to_owned());
                }
            }
            Ok(())
        } else {
            terminal.write_all(bytes)
        }
    }
}

type Action = Box<dyn FnOnce(&mut StepOutput<'_>) -> io::Result<()> + Send + Sync>;

enum Work {
    Command(Command),
    Action(Action),
}

impl fmt::Debug for Work {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Command(command) => command.fmt(formatter),
            Self::Action(_) => formatter.write_str("Action"),
        }
    }
}

/// 一个按分组、范围和目标展示的步骤。
#[derive(Debug)]
pub struct Step {
    group: String,
    scope: String,
    target: String,
    work: Work,
}

impl Step {
    /// 创建子进程步骤，分组和目标同时用于终端展示和日志文件名。
    pub fn new(group: impl Into<String>, target: impl Into<String>, command: Command) -> Self {
        Self {
            group: group.into(),
            scope: String::new(),
            target: target.into(),
            work: Work::Command(command),
        }
    }

    /// 创建在当前进程中执行的步骤，返回错误时记录诊断并停止后续步骤。
    pub fn action(
        group: impl Into<String>,
        target: impl Into<String>,
        action: impl FnOnce() -> io::Result<()> + Send + Sync + 'static,
    ) -> Self {
        Self::action_with_output(group, target, |_| action())
    }

    /// 创建可更新进度、写日志和执行子命令的进程内步骤。
    pub fn action_with_output(
        group: impl Into<String>,
        target: impl Into<String>,
        action: impl FnOnce(&mut StepOutput<'_>) -> io::Result<()> + Send + Sync + 'static,
    ) -> Self {
        Self {
            group: group.into(),
            scope: String::new(),
            target: target.into(),
            work: Work::Action(Box::new(action)),
        }
    }

    /// 设置工作范围，例如 `workspace` 或包名，在目标之前单独对齐展示。
    #[must_use]
    pub fn with_scope(mut self, scope: impl Into<String>) -> Self {
        self.scope = scope.into();
        self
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
    /// 默认模式下，日志文件名由步骤的分组、范围和目标组成，终端按步骤显示进度。
    /// 详细模式下，子进程继承终端，只显示原始输出。
    pub fn new(title: impl Into<String>, log_dir: impl Into<PathBuf>, verbose: bool) -> Self {
        Self { title: title.into(), log_dir: log_dir.into(), verbose }
    }

    /// 按顺序执行全部步骤，首个失败即停止；默认模式最后输出汇总行。
    ///
    /// 步骤自身的失败体现在返回的 [`Report`] 中，原因已输出到终端。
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
        let display = Display::new(
            steps.len(),
            width(|step| &step.group),
            width(|step| &step.scope),
            width(|step| &step.target),
        );
        display.header(&self.title, steps.len());
        let report = sequence(steps, |step| self.run_quiet(&display, step));
        display.summary(report, started.elapsed());
        Ok(report)
    }

    /// 默认模式：输出写入日志，终端显示 spinner，结束后留下结果行。
    fn run_quiet(&self, display: &Display, step: Step) -> bool {
        let Step { group, scope, target, work } = step;
        let name = step_name(&group, &scope, &target, '-');
        let log = self.log_dir.join(format!("{}.log", slug(&name)));
        let started = Instant::now();
        let spinner = display.start(&group, &scope, &target);
        let (message, failure) = match run_logged(work, &log, &spinner) {
            Ok(message) => (message, None),
            Err((status, reason)) => (String::new(), Some(Failure { status, reason, log: &log })),
        };
        let passed = failure.is_none();
        display.finish(&spinner, &StepResult {
            group: &group,
            scope: &scope,
            target: &target,
            elapsed: started.elapsed(),
            message: &message,
            failure,
        });
        passed
    }
}

fn run_logged(
    work: Work,
    path: &Path,
    spinner: &ProgressBar,
) -> Result<String, (Option<String>, Reason)> {
    let io_failure = |error: Error| (Some(error.to_string()), Reason::default());
    let log = File::create(path).map_err(io_failure)?;
    let is_action = matches!(work, Work::Action(_));
    let mut log = Mutex::new(log);
    let mut output = StepOutput { quiet: Some((&log, spinner)), ..StepOutput::default() };
    let result = match work {
        Work::Command(mut command) => output.run(&mut command),
        Work::Action(action) => action(&mut output),
    };
    let StepOutput { message, summary, .. } = output;
    match result {
        Ok(()) => Ok(message),
        Err(error) => {
            if is_action {
                let file = log
                    .get_mut()
                    .map_err(|_| io_failure(Error::other("log file lock is poisoned")))?;
                writeln!(file, "{error}").map_err(io_failure)?;
            }
            let reason = summary.reason();
            let status = (is_action || reason.rank.is_none()).then(|| error.to_string());
            Err((status, reason))
        },
    }
}

/// 按顺序执行，首个失败后其余计为跳过。
fn sequence(steps: Vec<Step>, mut run: impl FnMut(Step) -> bool) -> Report {
    let mut report = Report::default();
    for step in steps {
        if report.failed != 0 {
            report.skipped += 1;
            continue;
        }
        if run(step) {
            report.passed += 1;
        } else {
            report.failed += 1;
        }
    }
    report
}

/// 详细模式：子进程继承终端，只保留它的原始输出。
///
/// 步骤返回 I/O 错误时直接显示原因。
fn run_verbose(step: Step) -> bool {
    let result = match step.work {
        Work::Command(mut command) => {
            command.stdin(Stdio::null()).status().map(|status| status.success())
        },
        Work::Action(action) => action(&mut StepOutput::default()).map(|()| true),
    };
    match result {
        Ok(success) => success,
        Err(error) => {
            let name = step_name(&step.group, &step.scope, &step.target, ' ');
            eprintln!("error: `{name}`: {error}");
            false
        },
    }
}

fn step_name(group: &str, scope: &str, target: &str, separator: char) -> String {
    let mut name = group.to_owned();
    for part in [scope, target] {
        if !part.is_empty() {
            name.push(separator);
            name.push_str(part);
        }
    }
    name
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
