//! Streamed summary from child process: retain only the latest line and a diagnostic snippet that
//! best explains the failure reason, without preserving full output.

use console::strip_ansi_codes;

/// Maximum number of characters retained per line.
const MAX_CHARS: usize = 300;
/// Maximum number of lines retained by the diagnostic block.
const MAX_BLOCK: usize = 12;

/// Priority of failure reasons: smaller values indicate higher priority. For the same level, the
/// first encountered line is selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Rank {
    /// Specific compiler or tool errors, such as `error[E0425]: …`, `error: cannot find …`.
    Error,
    /// Test failed, i.e. the line containing `panicked at`, followed immediately
    /// by assertion information.
    Failure,
    /// Warning: Under `build.warnings = "deny"`, warnings themselves become reasons for failure.
    Warning,
    /// Aggregate lines for Cargo and test frameworks, such as `error: could not compile …` or
    /// `test x ... FAILED`, are used only when no more specific lines are present.
    Summary,
}

impl Rank {
    /// Singular and plural names for peer diagnosis. Summary rows are not counted.
    const fn noun(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Error => Some(("error", "errors")),
            Self::Failure => Some(("test failure", "test failures")),
            Self::Warning => Some(("warning", "warnings")),
            Self::Summary => None,
        }
    }
}

/// Failure reason: Several lines of text, plus the priority on the first line.
#[derive(Debug, Default)]
pub(crate) struct Reason {
    /// Priority of the first line; `None` if no diagnosable content is present and only the last
    /// line output is taken.
    pub(crate) rank: Option<Rank>,
    /// Reason text, line by line.
    pub(crate) lines: Vec<String>,
}

/// Summary of a continuous output (stdout or stderr).
#[derive(Debug, Default)]
pub(crate) struct Summary {
    /// Recent non-empty output line.
    latest: String,
    /// The diagnostic block most indicative of a failure, with the first line being the root cause.
    block: Vec<String>,
    /// Priority of the first row of the diagnostic block.
    rank: Option<Rank>,
    /// Whether appending further lines to the diagnostic block continues.
    recording: bool,
    /// Number of peer diagnostics appearing after the diagnostic block.
    more: usize,
}

impl Summary {
    /// Input a line of output (without newline). Return the cleaned text,
    /// return `None` for empty lines.
    pub(crate) fn line(&mut self, raw: &str) -> Option<&str> {
        let text = clean(raw);
        if text.trim().is_empty() {
            // Empty line ends the current diagnostic block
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
            // Diagnostic lines with lower priority also terminate the current diagnostic block,
            // without being mixed in.
            Some(_) => self.recording = false,
            // Backtrace hints are not helpful for problem localization and are not included in the
            // diagnostic block.
            _ if text.starts_with("note: run with `RUST_BACKTRACE") => self.recording = false,
            _ if self.recording && self.block.len() < MAX_BLOCK => self.block.push(text.clone()),
            _ => self.recording = false,
        }
        text.trim().clone_into(&mut self.latest);
        Some(&self.latest)
    }

    /// Failure reason: The earliest entry of the highest priority is diagnosed first, followed by
    /// the count of other entries at the same priority level. If no entries
    /// exist, the last line is output.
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

    /// Select the output that better explains the failure cause among two output paths.
    pub(crate) fn preferred(self, other: Self) -> Self {
        match (self.rank, other.rank) {
            (Some(a), Some(b)) if b < a => other,
            (None, Some(_)) => other,
            (None, None) if self.latest.is_empty() => other,
            _ => self,
        }
    }
}

/// Remove ANSI escape codes and other control characters, and limit length.
fn clean(raw: &str) -> String {
    strip_ansi_codes(raw.trim_end_matches('\r'))
        .chars()
        .filter(|c| !c.is_control() || *c == '\t')
        .map(|c| if c == '\t' { ' ' } else { c })
        .take(MAX_CHARS)
        .collect()
}

/// Determine whether a line can explain a failure and its priority.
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

/// A per-crate Cargo summary such as `` `moaterm` (lib) generated 1 warning ``. Exclude compiler
/// diagnostics that start with backticks, such as `` `#[panic_handler]` function required ``.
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
        // When a test fails, the panic information in stdout is more specific than the Cargo
        // summary line in stderr.
        const PANIC: &str = "thread 'x' panicked at src/lib.rs:1:1";
        let first = |a: Summary, b: Summary| a.preferred(b).reason().lines[0].clone();
        let stderr = feed(&["error: test failed, to rerun pass `--lib`"]);
        assert_eq!(first(stderr, feed(&[PANIC])), PANIC);
        let compile = feed(&["error[E0308]: mismatched types"]);
        assert_eq!(first(feed(&[PANIC]), compile), "error[E0308]: mismatched types");
        assert_eq!(first(Summary::default(), feed(&[PANIC])), PANIC);
    }
}
