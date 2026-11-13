//! 子进程输出的流式摘要：只保留最新一行和最能说明失败原因的一段诊断，不保存完整输出。

use console::strip_ansi_codes;

/// 单行保留的最大字符数。
const MAX_CHARS: usize = 300;
/// 诊断块保留的最大行数。
const MAX_BLOCK: usize = 12;

/// 失败原因的优先级，越小越优先；同级取最早出现的一行。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Rank {
    /// 编译器或工具的具体错误，例如 `error[E0425]: …`、`error: cannot find …`。
    Error,
    /// 测试失败，即 `panicked at` 所在行，其后紧跟断言信息。
    Failure,
    /// 警告；在 `build.warnings = "deny"` 下警告本身就是失败原因。
    Warning,
    /// Cargo 和测试框架的汇总行，例如 `error: could not compile …`、`test x ... FAILED`，
    /// 只在没有更具体的行时使用。
    Summary,
}

impl Rank {
    /// 同类诊断的单数与复数名称；汇总行不计数。
    const fn noun(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Error => Some(("error", "errors")),
            Self::Failure => Some(("test failure", "test failures")),
            Self::Warning => Some(("warning", "warnings")),
            Self::Summary => None,
        }
    }
}

/// 失败原因：若干行文本，以及首行的优先级。
#[derive(Debug, Default)]
pub(crate) struct Reason {
    /// 首行的优先级；没有可识别的诊断、只能取最后一行输出时为 `None`。
    pub(crate) rank: Option<Rank>,
    /// 原因文本，逐行。
    pub(crate) lines: Vec<String>,
}

/// 一路输出（stdout 或 stderr）的摘要。
#[derive(Debug, Default)]
pub(crate) struct Summary {
    /// 最近一行非空输出。
    latest: String,
    /// 目前最能说明失败原因的诊断块，首行即原因行。
    block: Vec<String>,
    /// 诊断块首行的优先级。
    rank: Option<Rank>,
    /// 是否仍在向诊断块追加后续行。
    recording: bool,
    /// 诊断块之后出现的同级诊断数。
    more: usize,
}

impl Summary {
    /// 送入一行输出（不含换行符）；返回清洗后的文本，空行返回 `None`。
    pub(crate) fn line(&mut self, raw: &str) -> Option<&str> {
        let text = clean(raw);
        if text.trim().is_empty() {
            // 空行结束当前诊断块
            self.recording = false;
            return None;
        }
        match rank(text.trim_start()) {
            Some(rank) if self.rank.is_none_or(|best| rank < best) => {
                self.rank = Some(rank);
                self.block = vec![text.trim_start().to_owned()];
                self.recording = true;
                self.more = 0;
            },
            Some(rank) if self.rank == Some(rank) => {
                self.more += 1;
                self.recording = false;
            },
            // 较低优先级的诊断行同样结束当前诊断块，不混入其中。
            Some(_) => self.recording = false,
            // 回溯提示对定位问题没有帮助，不放进诊断块。
            _ if text.starts_with("note: run with `RUST_BACKTRACE") => self.recording = false,
            _ if self.recording && self.block.len() < MAX_BLOCK => self.block.push(text.clone()),
            _ => self.recording = false,
        }
        text.trim().clone_into(&mut self.latest);
        Some(&self.latest)
    }

    /// 失败原因：优先级最高的最早一段诊断，其后注明同级诊断还有几条；
    /// 都没有时取最后一行输出。
    pub(crate) fn reason(self) -> Reason {
        if self.block.is_empty() {
            let lines = if self.latest.is_empty() { Vec::new() } else { vec![self.latest] };
            return Reason { rank: None, lines };
        }
        let mut lines = self.block;
        if let Some((one, many)) = self.rank.and_then(Rank::noun)
            && self.more != 0
        {
            let noun = if self.more == 1 { one } else { many };
            lines.push(format!("… and {} more {noun}", self.more));
        }
        Reason { rank: self.rank, lines }
    }

    /// 在两路输出中选出更能说明失败原因的一路。
    pub(crate) fn preferred(self, other: Self) -> Self {
        match (self.rank, other.rank) {
            (Some(a), Some(b)) if b < a => other,
            (None, Some(_)) => other,
            (None, None) if self.latest.is_empty() => other,
            _ => self,
        }
    }
}

/// 去掉 ANSI 转义和其他控制字符，并限制长度。
fn clean(raw: &str) -> String {
    strip_ansi_codes(raw.trim_end_matches('\r'))
        .chars()
        .filter(|c| !c.is_control() || *c == '\t')
        .map(|c| if c == '\t' { ' ' } else { c })
        .take(MAX_CHARS)
        .collect()
}

/// 判断一行能否说明失败原因，以及它的优先级。
fn rank(line: &str) -> Option<Rank> {
    let summary = line.starts_with("error: could not compile")
        || line.starts_with("error: warnings are denied")
        || line.starts_with("error: aborting due to")
        || line.strip_prefix("error: ").is_some_and(cargo_generated)
        || line.starts_with("error: test failed")
        || line.starts_with("error: process didn't exit successfully")
        || line.starts_with("warning: build failed")
        || line.strip_prefix("warning: ").is_some_and(cargo_generated)
        || line.starts_with("test result: FAILED")
        || (line.starts_with("test ") && line.ends_with("FAILED"));
    if summary {
        Some(Rank::Summary)
    } else if line.starts_with("error") || line.starts_with("Error:") {
        Some(Rank::Error)
    } else if line.contains("panicked at") {
        Some(Rank::Failure)
    } else if line.starts_with("warning") {
        Some(Rank::Warning)
    } else {
        None
    }
}

/// Cargo 的单 crate 汇总，例如 `` `moaterm` (lib) generated 1 warning ``；
/// 以反引号开头的编译器诊断（如 `` `#[panic_handler]` function required ``）不属于此类。
fn cargo_generated(message: &str) -> bool {
    message.starts_with('`') && message.contains(") generated ")
}

#[cfg(test)]
mod tests {
    use std::iter;

    use super::{MAX_BLOCK, Rank, Summary};

    fn feed(lines: &[&str]) -> Summary {
        let mut summary = Summary::default();
        for line in lines {
            summary.line(line);
        }
        summary
    }

    #[test]
    fn latest_tracks_last_non_empty_line() {
        let mut summary = Summary::default();
        assert_eq!(summary.line("   Compiling a"), Some("Compiling a"));
        assert_eq!(summary.line(""), None);
        assert_eq!(summary.line("\x1b[32m   Compiling b\r"), Some("Compiling b"));
        assert_eq!(summary.reason().lines, ["Compiling b"]);
    }

    #[test]
    fn reason_skips_cargo_summary_lines_and_keeps_the_diagnostic_block() {
        let summary = feed(&[
            "warning: this could be a `const fn`",
            "  --> src/lib.rs:1:1",
            "   |",
            "",
            "error: `moaterm` (lib) generated 1 warning",
            "error: warnings are denied by `build.warnings` configuration",
        ]);
        let reason = summary.reason();
        assert_eq!(reason.rank, Some(Rank::Warning));
        assert_eq!(reason.lines, [
            "warning: this could be a `const fn`",
            "  --> src/lib.rs:1:1",
            "   |"
        ]);
    }

    #[test]
    fn reason_prefers_errors_and_caps_the_block() {
        let summary = feed(&["warning: x", "error[E0425]: first", "error: second"]);
        assert_eq!(summary.reason().lines[0], "error[E0425]: first");
        let mut lines = vec!["error: long"];
        lines.extend(iter::repeat_n("  detail", 30));
        assert_eq!(feed(&lines).reason().lines.len(), MAX_BLOCK);
    }

    #[test]
    fn test_failures_show_the_first_panic_and_count_the_rest() {
        let summary = feed(&[
            "test a ... FAILED",
            "test b ... FAILED",
            "---- a stdout ----",
            "",
            "thread 'a' (1) panicked at src/lib.rs:1:1:",
            "assertion `left == right` failed",
            "  left: 1",
            " right: 2",
            "note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace",
            "",
            "thread 'b' (2) panicked at src/lib.rs:2:1:",
            "test result: FAILED. 0 passed; 2 failed",
        ]);
        assert_eq!(summary.reason().lines, [
            "thread 'a' (1) panicked at src/lib.rs:1:1:",
            "assertion `left == right` failed",
            "  left: 1",
            " right: 2",
            "… and 1 more test failure",
        ]);
    }

    #[test]
    fn backticked_diagnostics_are_errors_but_cargo_summaries_are_not() {
        let summary = feed(&[
            "error: `#[panic_handler]` function required, but not found",
            "",
            "error: aborting due to 1 previous error",
            "error: `x` (lib) generated 1 warning",
        ]);
        let reason = summary.reason();
        assert_eq!(reason.rank, Some(Rank::Error));
        assert_eq!(reason.lines, ["error: `#[panic_handler]` function required, but not found"]);
    }

    #[test]
    fn lower_ranked_lines_end_the_block() {
        let summary =
            feed(&["thread 'a' panicked at src/lib.rs:1:1:", "boom", "error: test failed"]);
        assert_eq!(summary.reason().lines, ["thread 'a' panicked at src/lib.rs:1:1:", "boom"]);
        let summary = feed(&["thread 'a' panicked at src/lib.rs:1:1:", "test result: FAILED. 0"]);
        assert_eq!(summary.reason().lines, ["thread 'a' panicked at src/lib.rs:1:1:"]);
    }

    #[test]
    fn preferred_picks_the_stream_with_the_better_reason() {
        // 测试失败时 stdout 的 panic 信息比 stderr 的 Cargo 汇总行更具体。
        const PANIC: &str = "thread 'x' panicked at src/lib.rs:1:1";
        let first = |a: Summary, b: Summary| a.preferred(b).reason().lines[0].clone();
        let stderr = feed(&["error: test failed, to rerun pass `--lib`"]);
        assert_eq!(first(stderr, feed(&[PANIC])), PANIC);
        let compile = feed(&["error[E0308]: mismatched types"]);
        assert_eq!(first(feed(&[PANIC]), compile), "error[E0308]: mismatched types");
        assert_eq!(first(Summary::default(), feed(&[PANIC])), PANIC);
    }
}
