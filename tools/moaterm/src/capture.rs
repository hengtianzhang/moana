//! Capture a child process's stdout and stderr through pipes. Write both streams to one log file
//! line by line and pass the latest line to the spinner.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Error, Read, Write};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::Mutex;
use std::thread;

use indicatif::ProgressBar;

use crate::summary::Summary;

/// Run a command to completion and return its exit status and a summary of whichever stream best
/// explains the failure.
///
/// Drain stdout and stderr on separate threads to keep full pipes from blocking the child. Record
/// log write errors and continue draining both pipes so the child can exit normally.
pub(crate) fn capture(
    command: &mut Command,
    log: &Mutex<File>,
    spinner: &ProgressBar,
) -> io::Result<(ExitStatus, Summary)> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| Error::new(error.kind(), format!("cannot start: {error}")))?;
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        return Err(Error::other("child output pipes are missing"));
    };
    let (out, err, status) = thread::scope(|scope| {
        let out = scope.spawn(|| pump(stdout, log, spinner));
        let err = scope.spawn(|| pump(stderr, log, spinner));
        let status = child.wait();
        (join(out.join()), join(err.join()), status)
    });
    let status = status?;
    let (out, err) = (out?, err?);
    // Prefer stderr when neither stream explains the failure. Diagnostics usually go to stderr.
    Ok((status, err.preferred(out)))
}

/// Reading thread result. Thread panic is considered a read failure.
fn join(result: thread::Result<io::Result<Summary>>) -> io::Result<Summary> {
    result.unwrap_or_else(|_| Err(Error::other("output reader panicked")))
}

/// Read one line at a time from output: write it verbatim to log, pass cleaned data to
/// digest and refresh spinner.
fn pump(stream: impl Read, log: &Mutex<File>, spinner: &ProgressBar) -> io::Result<Summary> {
    let mut summary = Summary::default();
    let mut reader = BufReader::new(stream);
    let mut line = Vec::new();
    let mut failure = None;
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        if failure.is_none() {
            let written = match log.lock() {
                Ok(mut file) => file.write_all(&line),
                Err(_) => Err(Error::other("log file lock is poisoned")),
            };
            // Note that this is a log write failure, not an error from the child process itself.
            failure = written
                .err()
                .map(|error| Error::new(error.kind(), format!("cannot write log: {error}")));
        }
        let text = String::from_utf8_lossy(&line);
        if let Some(latest) = summary.line(text.trim_end_matches('\n')) {
            spinner.set_message(latest.to_owned());
        }
    }
    failure.map_or(Ok(summary), Err)
}
