//! 终端绘制：基于 indicatif 的当前步骤 spinner 与总进度条，以及对齐的永久结果行。
//!
//! 标准错误是终端时，永久行经 [`MultiProgress::println`] 输出到进度条上方；
//! 否则 indicatif 不绘制进度，永久行直接写入标准错误。
//! 颜色、Unicode 图标由 `console` 按终端能力判断。

use std::borrow::Cow;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{env, fmt};

use console::{Alignment, Emoji, StyledObject, Term, pad_str, style, truncate_str};
use indicatif::{MultiProgress, ProgressBar, ProgressState, ProgressStyle};

use crate::runner::Report;
use crate::summary::{Rank, Reason};

/// spinner 的刷新间隔。
const TICK: Duration = Duration::from_millis(80);

/// 失败详情的缩进。
const INDENT: &str = "      ";

const PASS: Emoji<'_, '_> = Emoji("✔", "+");
const FAIL: Emoji<'_, '_> = Emoji("✘", "x");
const DOT: Emoji<'_, '_> = Emoji(" · ", " - ");
const ARROW: Emoji<'_, '_> = Emoji("→", "->");

/// 步骤状态，决定分组名的颜色：运行中青色，成功绿色，失败红色。
#[derive(Clone, Copy, Debug)]
enum State {
    Running,
    Passed,
    Failed,
}

/// 失败步骤的详情。
#[derive(Debug)]
pub(crate) struct Failure<'a> {
    /// 退出状态或启动错误，显示在耗时之后；已有可识别的诊断时为 `None`。
    pub(crate) status: Option<String>,
    /// 诊断摘要。
    pub(crate) reason: Reason,
    /// 完整日志的路径。
    pub(crate) log: &'a Path,
}

/// 一个步骤的展示数据。
#[derive(Debug)]
pub(crate) struct StepResult<'a> {
    pub(crate) group: &'a str,
    pub(crate) scope: &'a str,
    pub(crate) target: &'a str,
    pub(crate) elapsed: Duration,
    pub(crate) message: &'a str,
    /// 失败详情；成功时为 `None`。
    pub(crate) failure: Option<Failure<'a>>,
}

/// 一次运行的终端展示。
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
    /// 按各列标签的最大显示宽度对齐当前运行的步骤。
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

    /// 输出一条永久行；不绘制进度时直接写入标准错误。
    fn println(&self, line: &str) {
        if self.multi.is_hidden() {
            eprintln!("{line}");
        } else {
            // 写终端失败时退回直接输出，不让展示错误掩盖构建结果。
            let printed = self.multi.println(line);
            if printed.is_err() {
                eprintln!("{line}");
            }
        }
    }

    /// 输出标题。
    pub(crate) fn header(&self, title: &str, steps: usize) {
        let unit = if steps == 1 { "step" } else { "steps" };
        self.println("");
        self.println(&format!("  {}{}{steps} {unit}", paint(title).bold(), paint(DOT).dim()));
        self.println("");
    }

    /// 开始一个步骤，返回其 spinner；时间后面以灰色显示最新一行输出。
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
            // 写入内存缓冲，不会失败。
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

    /// 结束步骤：移除 spinner，输出结果行和失败详情，推进总进度。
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

    /// 输出汇总行并清除进度条。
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

    /// 失败详情：诊断逐行缩进，首行按级别着色；随后空一行给出日志路径，便于一眼找到。
    fn details(&self, failure: &Failure<'_>) {
        // 终端下截断到可用列宽，超出部分以省略号结尾；非终端原样输出。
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

    /// 分组、范围和目标分别对齐，分组按状态着色。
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

/// 按标准错误的颜色能力着色。
fn paint<D>(value: D) -> StyledObject<D> {
    style(value).for_stderr()
}

/// 在当前目录下的路径改为相对路径显示。
fn relative(path: &Path) -> PathBuf {
    env::current_dir()
        .ok()
        .and_then(|cwd| path.strip_prefix(cwd).ok().map(Path::to_path_buf))
        .unwrap_or_else(|| path.to_path_buf())
}

/// 耗时：一分钟内保留两位小数，例如 `1.42s`；更长时显示为 `2m05s`。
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
