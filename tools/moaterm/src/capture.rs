//! 子进程执行：管道读取 stdout 与 stderr，逐行写入同一个日志文件，并把最新一行交给 spinner。

use std::fs::File;
use std::io::{self, BufRead, BufReader, Error, Read, Write};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::Mutex;
use std::thread;

use indicatif::ProgressBar;

use crate::summary::Summary;

/// 运行命令直到退出，返回退出状态和两路输出中更能说明失败原因的那一路摘要。
///
/// 两个读线程分别排空 stdout 与 stderr，避免管道写满阻塞子进程；
/// 日志写入失败只记录错误，仍继续读完输出，确保子进程能正常退出。
pub(crate) fn capture(
    command: &mut Command,
    log: &Path,
    spinner: &ProgressBar,
) -> io::Result<(ExitStatus, Summary)> {
    let log = Mutex::new(File::create(log)?);
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| Error::new(error.kind(), format!("cannot start: {error}")))?;
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        return Err(Error::other("child output pipes are missing"));
    };
    let (out, err, status) = thread::scope(|scope| {
        let out = scope.spawn(|| pump(stdout, &log, spinner));
        let err = scope.spawn(|| pump(stderr, &log, spinner));
        let status = child.wait();
        (join(out.join()), join(err.join()), status)
    });
    let status = status?;
    let (out, err) = (out?, err?);
    // 两路同样说明不了原因时以 stderr 为准：失败信息通常写在 stderr。
    Ok((status, err.preferred(out)))
}

/// 读线程的结果；线程 panic 视为读取失败。
fn join(result: thread::Result<io::Result<Summary>>) -> io::Result<Summary> {
    result.unwrap_or_else(|_| Err(Error::other("output reader panicked")))
}

/// 逐行读取一路输出：原样写入日志，清洗后送入摘要并刷新 spinner。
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
            // 注明是日志写入失败，避免被误读为子进程自身的错误。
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
