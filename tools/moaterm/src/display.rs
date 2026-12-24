//! Terminal drawing: progress spinner and total progress bar based on indicatif, along with a
//! permanently aligned result line.
//!
//! When stderr is a terminal, output is permanently sent to the top of the progress bar via
//! [`MultiProgress::println`]. Otherwise, indicatif does not draw progress and writes directly to
//! stderr.
//! Color and Unicode icons are determined by the `console` based on terminal capabilities.

use std::borrow::Cow;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{env, fmt};

use console::{Alignment, Emoji, StyledObject, Term, pad_str, style, truncate_str};
use indicatif::{MultiProgress, ProgressBar, ProgressState, ProgressStyle};

use crate::runner::Report;
use crate::summary::{Rank, Reason};

/// Refresh interval for the spinner.
const TICK: Duration = Duration::from_millis(80);

/// Indentation of failure details.
const INDENT: &str = "      ";

const PASS: Emoji<'_, '_> = Emoji("✔", "+");
const FAIL: Emoji<'_, '_> = Emoji("✘", "x");
const DOT: Emoji<'_, '_> = Emoji(" · ", " - ");
const ARROW: Emoji<'_, '_> = Emoji("→", "->");

/// Step state determines group name color: running - cyan, successful - green, failed - red.
#[derive(Clone, Copy, Debug)]
enum State {
    Running,
    Passed,
    Failed,
}

/// Details of the failed step.
#[derive(Debug)]
pub(crate) struct Failure<'a> {
    /// Exit status or startup error shown after a delay; `None` if a recognizable diagnosis is
    /// already available.
    pub(crate) status: Option<String>,
    /// Diagnosis summary.
    pub(crate) reason: Reason,
    /// Path to the complete log.
    pub(crate) log: &'a Path,
}

/// Data display for a step.
#[derive(Debug)]
pub(crate) struct StepResult<'a> {
    pub(crate) group: &'a str,
    pub(crate) scope: &'a str,
    pub(crate) target: &'a str,
    pub(crate) elapsed: Duration,
    pub(crate) message: &'a str,
    /// Failure details; `None` on success.
    pub(crate) failure: Option<Failure<'a>>,
}

/// Terminal display for a single run.
#[derive(Debug)]
pub(crate) struct Display {
    multi: MultiProgress,
    overall: ProgressBar,
    group_width: usize,
    scope_width: usize,
    target_width: usize,
    unicode: bool,
}

impl Display {
    /// Align the currently running step according to the maximum display
    /// width of each column label.
    pub(crate) fn new(
        total: usize,
        group_width: usize,
        scope_width: usize,
        target_width: usize,
    ) -> Self {
        let unicode = Term::stderr().features().wants_emoji();
        let multi = MultiProgress::new();
        let chars = if unicode { "━╸─" } else { "=> " };
        let overall = multi.add(
            ProgressBar::new(total as u64).with_style(
                ProgressStyle::with_template("  {bar:32.cyan/blue} {pos}/{len}")
                    .expect("valid progress template")
                    .progress_chars(chars),
            ),
        );
        Self { multi, overall, group_width, scope_width, target_width, unicode }
    }

    /// Output a permanent line. Write directly to standard error when no progress is being drawn.
    fn println(&self, line: &str) {
        if self.multi.is_hidden() {
            eprintln!("{line}");
        } else {
            // On terminal write failure, revert to direct output, avoiding error masking that would
            // obscure build results.
            let printed = self.multi.println(line);
            if printed.is_err() {
                eprintln!("{line}");
            }
        }
    }

    /// Output title.
    pub(crate) fn header(&self, title: &str, steps: usize) {
        let unit = if steps == 1 { "step" } else { "steps" };
        self.println("");
        self.println(&format!("  {}{}{steps} {unit}", paint(title).bold(), paint(DOT).dim()));
        self.println("");
    }

    /// Start a step, return its spinner. Display the latest line of output in gray after the time.
    pub(crate) fn start(&self, group: &str, scope: &str, target: &str) -> ProgressBar {
        let ticks: &[&str] = if self.unicode {
            &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏", " "]
        } else {
            &["|", "/", "-", "\\", " "]
        };
        let style = ProgressStyle::with_template(
            "  {spinner:.cyan} {prefix}  {elapsed_step:>6}  {wide_msg:.dim}",
        )
        .expect("valid spinner template")
        .tick_strings(ticks)
        .with_key("elapsed_step", |state: &ProgressState, w: &mut dyn fmt::Write| {
            // Write to memory buffer without failure.
            let _ = w.write_str(&duration(state.elapsed()));
        });
        let spinner = self.multi.insert_before(
            &self.overall,
            ProgressBar::new_spinner().with_style(style).with_prefix(self.columns(
                group,
                scope,
                target,
                State::Running,
            )),
        );
        spinner.enable_steady_tick(TICK);
        spinner
    }

    /// End step: Remove spinner, output result line and failure details, advance overall progress.
    pub(crate) fn finish(&self, spinner: &ProgressBar, result: &StepResult<'_>) {
        spinner.finish_and_clear();
        self.multi.remove(spinner);
        let failure = result.failure.as_ref();
        let (icon, state) = match failure {
            None => (paint(PASS).green(), State::Passed),
            Some(_) => (paint(FAIL).red(), State::Failed),
        };
        let mut line = format!(
            "  {icon} {}  {:>6}",
            self.columns(result.group, result.scope, result.target, state),
            duration(result.elapsed)
        );
        if let Some(status) = failure.and_then(|failure| failure.status.as_deref()) {
            let _ = write!(line, "  {}", paint(status).dim());
        }
        if failure.is_none() && !result.message.is_empty() {
            let _ = write!(line, "  {}", paint(result.message).dim());
        }
        self.println(&line);
        if let Some(failure) = failure {
            self.details(failure);
        }
        self.overall.inc(1);
    }

    /// Output summary row and clear progress bar.
    pub(crate) fn summary(&self, report: Report, elapsed: Duration) {
        self.overall.finish_and_clear();
        let mut parts = Vec::new();
        let icon = if report.success() {
            parts.push(paint(format!("{} passed", report.passed)).green().bold().to_string());
            paint(PASS).green()
        } else {
            parts.push(paint(format!("{} failed", report.failed)).red().bold().to_string());
            parts.push(format!("{} passed", report.passed));
            if report.skipped != 0 {
                parts.push(format!("{} skipped", report.skipped));
            }
            paint(FAIL).red()
        };
        parts.push(duration(elapsed));
        let separator = paint(DOT).dim().to_string();
        self.println("");
        self.println(&format!("  {icon} {}", parts.join(&separator)));
    }

    /// Failure details: Diagnose with line-by-line indentation, with the first line color-coded by
    /// level. Then an empty line followed by the log path for quick location.
    fn details(&self, failure: &Failure<'_>) {
        // Truncate to available column width in terminal, appending ellipsis for overflow. Preserve
        // original output otherwise.
        let width = Term::stderr()
            .size_checked()
            .map(|(_, columns)| usize::from(columns).saturating_sub(INDENT.len() + 1));
        for (index, line) in failure.reason.lines.iter().enumerate() {
            let line = match width {
                Some(width) => truncate_str(line, width, "…"),
                None => Cow::Borrowed(line.as_str()),
            };
            let line = match failure.reason.rank {
                Some(Rank::Warning) if index == 0 => paint(line).yellow().to_string(),
                Some(_) if index == 0 => paint(line).red().to_string(),
                _ => line.into_owned(),
            };
            self.println(&format!("{INDENT}{line}"));
        }
        if !failure.reason.lines.is_empty() {
            self.println("");
        }
        self.println(&format!(
            "{INDENT}{} {} {}",
            paint(ARROW).cyan().bold(),
            paint("full log").bold(),
            paint(relative(failure.log).display()).cyan().underlined()
        ));
    }

    /// Group, range, and target are aligned separately. Groups are shaded by state.
    fn columns(&self, group: &str, scope: &str, target: &str, state: State) -> String {
        let group = paint(pad_str(group, self.group_width, Alignment::Left, None)).bold();
        let group = match state {
            State::Running => group.cyan(),
            State::Passed => group.green(),
            State::Failed => group.red(),
        };
        let mut columns = group.to_string();
        for (value, width) in [(scope, self.scope_width), (target, self.target_width)] {
            if width != 0 {
                let _ = write!(columns, " {}", pad_str(value, width, Alignment::Left, None));
            }
        }
        columns
    }
}

/// Colorize stderr based on capability.
fn paint<D>(value: D) -> StyledObject<D> {
    style(value).for_stderr()
}

/// Change the display of paths under the current directory to relative paths.
fn relative(path: &Path) -> PathBuf {
    env::current_dir()
        .ok()
        .and_then(|cwd| path.strip_prefix(cwd).ok().map(Path::to_path_buf))
        .unwrap_or_else(|| path.to_path_buf())
}

/// Duration: show with two decimal places within one minute, e.g. `1.42s`. For longer durations,
/// display as `2m05s`.
fn duration(elapsed: Duration) -> String {
    let secs = elapsed.as_secs();
    if secs < 60 {
        format!("{:.2}s", elapsed.as_secs_f64())
    } else {
        format!("{}m{:02}s", secs / 60, secs % 60)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use console::strip_ansi_codes;

    use super::{Display, State, duration};

    #[test]
    fn durations_are_compact() {
        assert_eq!(duration(Duration::from_millis(0)), "0.00s");
        assert_eq!(duration(Duration::from_millis(1234)), "1.23s");
        assert_eq!(duration(Duration::from_secs(125)), "2m05s");
    }

    #[test]
    fn scopes_and_targets_occupy_separate_columns() {
        let display = Display::new(3, 6, 9, 5);
        for (group, scope, target, expected) in [
            ("fmt", "workspace", "", "fmt    workspace      "),
            ("build", "workspace", "host", "build  workspace host "),
            ("build", "apps", "cross", "build  apps      cross"),
        ] {
            let columns = display.columns(group, scope, target, State::Passed);
            assert_eq!(strip_ansi_codes(&columns), expected);
        }
    }
}
