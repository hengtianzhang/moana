//! `Runner` 公开接口测试：步骤计数、首个失败即停止、日志落盘。
//!
//! 测试进程的标准错误不是终端，走纯文本输出路径。

use std::path::PathBuf;
use std::process::{self, Command};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{env, fs};

use moaterm::{Report, Runner, Step};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

/// 每个测试独占的日志目录。
fn log_dir() -> PathBuf {
    let sequence = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    env::temp_dir().join(format!("moaterm-runner-{}-{sequence}", process::id()))
}

fn shell(group: &str, target: &str, script: &str) -> Step {
    let mut command = Command::new("sh");
    command.args(["-c", script]);
    Step::new(group, target, command)
}

#[test]
fn all_steps_pass_and_logs_keep_both_streams() {
    let dir = log_dir();
    let report = Runner::new("test", &dir, false)
        .run(vec![
            shell("build", "host", "echo out-line; echo err-line >&2"),
            shell("build", "cross", "true"),
        ])
        .unwrap();
    assert_eq!(report, Report { passed: 2, failed: 0, skipped: 0 });
    assert!(report.success());
    let log = fs::read_to_string(dir.join("build-host.log")).unwrap();
    assert!(log.contains("out-line"));
    assert!(log.contains("err-line"));
    assert!(dir.join("build-cross.log").is_file());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn first_failure_stops_and_skips_the_rest() {
    let dir = log_dir();
    let report = Runner::new("test", &dir, false)
        .run(vec![
            shell("fmt", "workspace", "true"),
            shell("clippy", "host", "echo 'error: broken' >&2; exit 3"),
            shell("doc", "host", "touch should-not-run"),
        ])
        .unwrap();
    assert_eq!(report, Report { passed: 1, failed: 1, skipped: 1 });
    assert!(!report.success());
    assert!(fs::read_to_string(dir.join("clippy-host.log")).unwrap().contains("error: broken"));
    assert!(!dir.join("doc-host.log").exists());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_command_that_cannot_start_is_a_failed_step() {
    let dir = log_dir();
    let missing = Step::new("run", "missing", Command::new("/nonexistent/moaterm-test-binary"));
    let report = Runner::new("test", &dir, false).run(vec![missing]).unwrap();
    assert_eq!(report, Report { passed: 0, failed: 1, skipped: 0 });
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn verbose_mode_does_not_write_logs() {
    let dir = log_dir();
    let report =
        Runner::new("test", &dir, true).run(vec![shell("test", "host", "exit 0")]).unwrap();
    assert_eq!(report, Report { passed: 1, failed: 0, skipped: 0 });
    assert!(!dir.exists());
}
