//! Distinguish between upload rejected, upload result unknown, and index not yet synchronized.

use std::io::{self, Error, ErrorKind};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use moaterm::StepOutput;
use serde::Deserialize;

const INDEX: &str = "https://index.crates.io";
const INDEX_TIMEOUT: Duration = Duration::from_mins(1);
const POLL_INTERVAL: Duration = Duration::from_secs(2);

const RATE_LIMIT_FALLBACK: Duration = Duration::from_mins(1);
const MAX_RATE_LIMIT_WAIT: Duration = Duration::from_mins(15);
const MAX_RATE_LIMIT_RETRIES: u32 = 3;

pub(super) fn is_crates_io(registry: &str) -> bool {
    matches!(
        registry,
        "https://github.com/rust-lang/crates.io-index" | "sparse+https://index.crates.io/"
    )
}

/// Pre-release queries are idempotent and can be retried in case of transient network errors.
pub(super) fn already_published(name: &str, version: &str) -> io::Result<bool> {
    for _ in 0..2 {
        match lookup(name, version) {
            Err(error) if error.kind() == ErrorKind::TimedOut => thread::sleep(POLL_INTERVAL),
            result => return result,
        }
    }
    lookup(name, version)
}

pub(super) fn upload(
    output: &mut StepOutput<'_>,
    command: &mut Command,
    name: &str,
    version: &str,
    wait: bool,
) -> io::Result<()> {
    let started = Instant::now();
    let mut retries = 0;
    loop {
        output.message("Uploading to crates.io")?;
        let response = command.stdin(Stdio::null()).output()?;
        output.record(&response.stdout, &response.stderr)?;
        if response.status.success() {
            confirm(output, name, version)?;
            return output.message("Published");
        }

        match upload_error(&String::from_utf8_lossy(&response.stderr), SystemTime::now()) {
            UploadError::Uncertain => {
                output.message("Upload result unknown, checking crates.io index")?;
                confirm(output, name, version)?;
                return output.message("Published");
            },
            UploadError::RateLimited(delay) if !wait => {
                return Err(Error::other(format!(
                    "crates.io rate limited the upload, try again in {}s or use --wait",
                    delay.as_secs()
                )));
            },
            UploadError::RateLimited(delay)
                if retries < MAX_RATE_LIMIT_RETRIES
                    && delay <= MAX_RATE_LIMIT_WAIT.saturating_sub(started.elapsed()) =>
            {
                retries += 1;
                output.message(&format!(
                    "Rate limited, retry {retries}/{MAX_RATE_LIMIT_RETRIES} in {}s",
                    delay.as_secs()
                ))?;
                thread::sleep(delay);
                if already_published(name, version)? {
                    return output.message("Already published");
                }
            },
            UploadError::RateLimited(delay) => {
                return Err(Error::other(format!(
                    "crates.io rate limit retry budget exhausted, try again in {}s",
                    delay.as_secs()
                )));
            },
            UploadError::Fatal => return Err(Error::other(response.status.to_string())),
        }
    }
}

fn confirm(output: &mut StepOutput<'_>, name: &str, version: &str) -> io::Result<()> {
    output.message("Waiting for crates.io index")?;
    let start = Instant::now();
    loop {
        let last_error = match lookup(name, version) {
            Ok(true) => return Ok(()),
            Ok(false) => None,
            Err(error) if error.kind() == ErrorKind::TimedOut => Some(error),
            Err(error) => return Err(error),
        };
        if start.elapsed() >= INDEX_TIMEOUT {
            let detail = last_error.map_or_else(String::new, |error| format!(" ({error})"));
            return Err(Error::other(format!(
                "{name} v{version} could not be confirmed in the crates.io index{detail}. Rerun publish to resume."
            )));
        }
        thread::sleep(POLL_INTERVAL);
    }
}

#[derive(Deserialize)]
struct IndexEntry {
    vers: String,
}

fn lookup(name: &str, version: &str) -> io::Result<bool> {
    let url = format!("{INDEX}/{}", sparse_path(name));
    let response = Command::new("curl")
        .args([
            "--disable",
            "--silent",
            "--show-error",
            "--connect-timeout",
            "4",
            "--max-time",
            "8",
            "--header",
            "Cache-Control: no-cache",
            "--write-out",
            "\n%{http_code}",
            &url,
        ])
        .output()
        .map_err(|error| {
            Error::new(error.kind(), format!("cannot query the index with curl: {error}"))
        })?;
    if !response.status.success() {
        let kind = match response.status.code() {
            Some(5 | 6 | 7 | 18 | 28 | 52 | 55 | 56) => ErrorKind::TimedOut,
            _ => ErrorKind::Other,
        };
        let message = String::from_utf8_lossy(&response.stderr);
        return Err(Error::new(kind, format!("GET {url} failed: {}", message.trim())));
    }
    let response = String::from_utf8(response.stdout).map_err(Error::other)?;
    index_response(&url, version, &response)
}

fn index_response(url: &str, version: &str, response: &str) -> io::Result<bool> {
    let (body, status) =
        response.rsplit_once('\n').ok_or_else(|| Error::other("missing HTTP status"))?;
    match status {
        "200" => {
            for line in body.lines() {
                let entry: IndexEntry = serde_json::from_str(line).map_err(|error| {
                    Error::other(format!("invalid crates.io index at {url}: {error}"))
                })?;
                if entry.vers == version {
                    return Ok(true);
                }
            }
            Ok(false)
        },
        "404" => Ok(false),
        "408" | "429" | "500" | "502" | "503" | "504" => {
            Err(Error::new(ErrorKind::TimedOut, format!("GET {url} returned HTTP {status}")))
        },
        _ => Err(Error::other(format!("GET {url} returned HTTP {status}"))),
    }
}

fn sparse_path(name: &str) -> String {
    let name = name.to_ascii_lowercase();
    match name.len() {
        1 => format!("1/{name}"),
        2 => format!("2/{name}"),
        3 => format!("3/{}/{name}", &name[..1]),
        _ => format!("{}/{}/{name}", &name[..2], &name[2..4]),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum UploadError {
    RateLimited(Duration),
    Uncertain,
    Fatal,
}

fn upload_error(stderr: &str, now: SystemTime) -> UploadError {
    if stderr.contains("already exists on `crates-io`") {
        return UploadError::Uncertain;
    }
    let Some((_, detail)) = stderr.split_once("error: failed to publish ") else {
        return UploadError::Fatal;
    };
    if detail.contains("status 429") || detail.contains("200 OK response, got 429") {
        if detail.contains("in the last 24 hours") {
            return UploadError::Fatal;
        }
        let header = detail.lines().find_map(|line| {
            let (name, value) = line.trim().split_once(':')?;
            name.eq_ignore_ascii_case("retry-after").then_some(value.trim())
        });
        let body = detail
            .split_once("Please try again after ")
            .and_then(|(_, date)| date.split_once(" GMT"))
            .map(|(date, _)| format!("{date} GMT"));
        let delay = header
            .and_then(|value| retry_after(value, now))
            .or_else(|| body.as_deref().and_then(|value| retry_after(value, now)));
        return UploadError::RateLimited(delay.unwrap_or(RATE_LIMIT_FALLBACK));
    }
    if ["[18]", "[28]", "[52]", "[55]", "[56]", "transfer too slow:"]
        .iter()
        .any(|message| detail.contains(message))
        || detail.contains("status 5")
        || detail.contains("200 OK response, got 5")
        || detail.contains("already uploaded")
    {
        return UploadError::Uncertain;
    }
    UploadError::Fatal
}

fn retry_after(value: &str, now: SystemTime) -> Option<Duration> {
    if let Ok(secs) = value.parse() {
        return Some(Duration::from_secs(secs));
    }
    let deadline = httpdate::parse_http_date(value).ok()?;
    let delay = deadline.duration_since(now).unwrap_or_default();
    Some(Duration::from_secs(delay.as_secs() + u64::from(delay.subsec_nanos() != 0)))
}

#[cfg(test)]
mod tests {
    use std::io::ErrorKind;
    use std::time::{Duration, SystemTime};

    use super::{RATE_LIMIT_FALLBACK, UploadError, index_response, upload_error};

    #[test]
    fn index_distinguishes_missing_versions_from_failed_requests() {
        let index = "{\"vers\":\"0.9.0\",\"yanked\":true}\n{\"vers\":\"0.9.1\"}\n\n200";
        assert!(index_response("index", "0.9.0", index).unwrap());
        assert!(!index_response("index", "0.9", index).unwrap());
        assert!(!index_response("index", "0.9.0", "\n404").unwrap());
        assert!(index_response("index", "0.9.0", "<html>\n200").is_err());
        assert_eq!(
            index_response("index", "0.9.0", "\n503").unwrap_err().kind(),
            ErrorKind::TimedOut
        );
    }

    #[test]
    fn upload_rate_limit_uses_retry_after_from_cargo_diagnostics() {
        const UPLOAD: &str =
            "error: failed to publish moa_test v0.9.0 to registry at https://crates.io";
        let now = httpdate::parse_http_date("Wed, 21 Oct 2015 07:28:00 GMT").unwrap();
        for (detail, delay) in [
            (
                "the remote server responded with an error (status 429 Too Many Requests): Please try again after Wed, 21 Oct 2015 07:28:10 GMT and see https://crates.io/docs/rate-limits for more details.",
                Duration::from_secs(10),
            ),
            (
                "failed to get a 200 OK response, got 429\nheaders:\n\tretry-after: 23",
                Duration::from_secs(23),
            ),
            ("failed to get a 200 OK response, got 429", RATE_LIMIT_FALLBACK),
        ] {
            let message = format!("{UPLOAD}\n\nCaused by:\n  {detail}");
            assert_eq!(upload_error(&message, now), UploadError::RateLimited(delay));
        }
    }

    #[test]
    fn upload_timeout_is_uncertain_and_unrelated_errors_are_fatal() {
        let now = SystemTime::UNIX_EPOCH;
        let upload = "error: failed to publish moa_test v0.9.0 to registry at https://crates.io\n";
        assert_eq!(
            upload_error(&format!("{upload}[28] Timeout was reached"), now),
            UploadError::Uncertain
        );
        assert_eq!(
            upload_error(
                &format!("{upload}(status 429): too many versions in the last 24 hours"),
                now
            ),
            UploadError::Fatal
        );
        assert_eq!(
            upload_error(&format!("{upload}(status 403 Forbidden)"), now),
            UploadError::Fatal
        );
        assert_eq!(
            upload_error("error: failed to get a dependency\n[28] Timeout was reached", now),
            UploadError::Fatal
        );
    }
}
