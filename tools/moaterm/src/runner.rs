//! Execute steps in order: halt on first failure, otherwise count as skipped.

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

/// Output for in-process steps. Default mode logs and updates progress. Detailed mode writes
/// directly to terminal.
#[derive(Debug, Default)]
pub struct StepOutput<'a> {
    quiet: Option<(&'a Mutex<File>, &'a ProgressBar)>,
    message: String,
    summary: Summary,
}

impl StepOutput<'_> {
    /// Display and log progress messages. Retain the last message upon step success.
    ///
    /// # Errors
    ///
    /// Returns an error if logging or terminal write fails.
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

    /// Execute a subcommand and forward its output in real time. Terminate the current operation if
    /// the subcommand fails.
    ///
    /// # Errors
    ///
    /// Returns an error when a subcommand fails, fails to start, or cannot record output.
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

    /// Record output from child processes for use in subsequent steps that need to decide actions
    /// based on exit status.
    ///
    /// # Errors
    ///
    /// Returns an error if logging or terminal write fails.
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

/// A step-by-step illustration grouped by category, range, and target.
#[derive(Debug)]
pub struct Step {
    group: String,
    scope: String,
    target: String,
    work: Work,
}

impl Step {
    /// Steps to create a child process, with grouping and target used for both terminal
    /// display and log filename.
    pub fn new(group: impl Into<String>, target: impl Into<String>, command: Command) -> Self {
        Self {
            group: group.into(),
            scope: String::new(),
            target: target.into(),
            work: Work::Command(command),
        }
    }

    /// Create steps for execution within the current process, logging diagnostics and halting
    /// subsequent steps upon error.
    pub fn action(
        group: impl Into<String>,
        target: impl Into<String>,
        action: impl FnOnce() -> io::Result<()> + Send + Sync + 'static,
    ) -> Self {
        Self::action_with_output(group, target, |_| action())
    }

    /// Create an in-process step that supports updateable progress, logging, and
    /// execution of subcommands.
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

    /// Set the workspace scope, for example `workspace` or package name, and align it for display
    /// prior to the target.
    #[must_use]
    pub fn with_scope(mut self, scope: impl Into<String>) -> Self {
        self.scope = scope.into();
        self
    }
}

/// Counter of execution results per run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Number of steps to success.
    pub passed: usize,
    /// Number of failed steps. Stops at the first failure, thus at most 1.
    pub failed: usize,
    /// Number of steps not executed due to prior failure.
    pub skipped: usize,
}

impl Report {
    /// Did all steps succeed. If any step was skipped, a failure must have occurred earlier.
    #[must_use]
    pub const fn success(&self) -> bool {
        self.failed == 0
    }
}

/// Step executor.
#[derive(Debug)]
pub struct Runner {
    title: String,
    log_dir: PathBuf,
    verbose: bool,
}

impl Runner {
    /// Create an executor.
    ///
    /// In default mode, the log filename is composed of the step group, range, and target. Progress
    /// is displayed at the terminal per step. In detailed mode, the child process inherits the
    /// terminal and displays only the original output.
    pub fn new(title: impl Into<String>, log_dir: impl Into<PathBuf>, verbose: bool) -> Self {
        Self { title: title.into(), log_dir: log_dir.into(), verbose }
    }

    /// Execute all steps in order. Halt on the first failure. The default mode outputs
    /// a summary line at the end.
    ///
    /// Failure of a step is reflected in the returned [`Report`], with the reason
    /// already printed to the terminal.
    ///
    /// # Errors
    ///
    /// Returns an I/O error when the log directory creation fails.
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

    /// Default mode: output written to log, spinner displayed in terminal, result
    /// line left after completion.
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

/// Execute in order. If the first fails, the rest are considered skipped.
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

/// Verbose mode: the child process inherits the terminal, retaining only its original output.
///
/// Return I/O error reasons directly when a step fails.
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

/// Convert step names to filenames: retain letters, digits, `-`, `_`, `.`.
/// Replace all else with `-`.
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
