//! `Runner` public interface testing: step counting, stop on first failure, log persistence.
//!
//! Each use case runs in a sub-process that captures output. Stderr is piped through, following a
//! pure text output path. Avoid terminal drawing and subcommand output bypassing libtest capture,
//! treat expected failures as test errors.

use std::io::Error;
use std::path::PathBuf;
use std::process::{self, Command};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{env, fs, thread};

use moaterm::{Report, Runner, Step};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

/// Get test case name from the libtest thread, re-run it, and capture both output streams.
/// The child process writes a completion marker after all assertions, preventing unexecuted test
/// cases from being considered successful.
fn isolated(test: impl FnOnce()) {
    const CHILD: &str = "MOATERM_RUNNER_TEST_CHILD";
    if let Some(marker) = env::var_os(CHILD) {
        test();
        fs::write(marker, []).unwrap();
        return;
    }
    let current = thread::current();
    let name = current.name().expect("libtest must name the test thread");
    let dir = log_dir();
    // The directory must be created successfully to prevent reusing a PID while treating residual
    // flags as success from the current operation.
    fs::create_dir(&dir).unwrap();
    let marker = dir.join("complete");
    let output = Command::new(env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture", "--color", "never"])
        .env(CHILD, &marker)
        .output();
    let completed = marker.is_file();
    fs::remove_dir_all(dir).unwrap();
    let output = output.unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && completed,
        "isolated test `{name}` did not pass: {} (completed: {completed})\nstdout:\n{stdout}\nstderr:\n{stderr}",
        output.status
    );
}

/// Each test has its own dedicated log directory.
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
    isolated(|| {
        let dir = log_dir();
        let report = Runner::new("test", &dir, false)
            .run(vec![
                shell("build", "host", "echo out-line; echo err-line >&2").with_scope("workspace"),
                shell("build", "cross", "true"),
            ])
            .unwrap();
        assert_eq!(report, Report { passed: 2, failed: 0, skipped: 0 });
        assert!(report.success());
        let log = fs::read_to_string(dir.join("build-workspace-host.log")).unwrap();
        assert!(log.contains("out-line"));
        assert!(log.contains("err-line"));
        assert!(dir.join("build-cross.log").is_file());
        fs::remove_dir_all(dir).unwrap();
    });
}

#[test]
fn first_failure_stops_and_skips_the_rest() {
    isolated(|| {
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
    });
}

#[test]
fn failed_action_logs_its_error_and_skips_the_next_command() {
    isolated(|| {
        let dir = log_dir();
        let report = Runner::new("test", &dir, false)
            .run(vec![
                shell("build", "kernel", "true"),
                Step::action("package", "boot", || Err(Error::other("missing kernel ELF"))),
                shell("build", "loader", "false"),
            ])
            .unwrap();
        assert_eq!(report, Report { passed: 1, failed: 1, skipped: 1 });
        assert_eq!(
            fs::read_to_string(dir.join("package-boot.log")).unwrap(),
            "missing kernel ELF\n"
        );
        assert!(!dir.join("build-loader.log").exists());
        fs::remove_dir_all(dir).unwrap();
    });
}

#[test]
fn action_keeps_progress_and_multiple_commands_in_one_log() {
    isolated(|| {
        let dir = log_dir();
        let step = Step::action_with_output("publish", "crate", |output| {
            output.message("Checking index")?;
            output.run(Command::new("sh").args(["-c", "echo packaged"]))?;
            output.record(b"upload stdout\n", b"upload stderr\n")?;
            output.message("Published")
        });
        let report = Runner::new("test", &dir, false).run(vec![step]).unwrap();
        assert!(report.success());
        assert_eq!(
            fs::read_to_string(dir.join("publish-crate.log")).unwrap(),
            "Checking index\npackaged\nupload stdout\nupload stderr\nPublished\n"
        );
        fs::remove_dir_all(dir).unwrap();
    });
}

#[test]
fn a_command_that_cannot_start_is_a_failed_step() {
    isolated(|| {
        let dir = log_dir();
        let missing = Step::new("run", "missing", Command::new("/nonexistent/moaterm-test-binary"));
        let report = Runner::new("test", &dir, false).run(vec![missing]).unwrap();
        assert_eq!(report, Report { passed: 0, failed: 1, skipped: 0 });
        fs::remove_dir_all(dir).unwrap();
    });
}

#[test]
fn verbose_mode_does_not_write_logs() {
    isolated(|| {
        let dir = log_dir();
        let report =
            Runner::new("test", &dir, true).run(vec![shell("test", "host", "exit 0")]).unwrap();
        assert_eq!(report, Report { passed: 1, failed: 0, skipped: 0 });
        assert!(!dir.exists());
    });
}
