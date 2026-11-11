//! `update.log`, in the app's data folder: every step of every update (the
//! check, the download, the signature, the installer and its exit code),
//! from the app and from the Windows helper script (`install`), which
//! writes the same kind of line. A Windows app has no console for
//! `eprintln!`, so this is where a failed update says why.
//!
//! Each line is `<UTC time> <LEVEL> <message>`, the helper's messages
//! starting `helper: `. Kept to the last few hundred KB. The lines go to
//! `tracing` too, for a terminal when there is one.

use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::PathBuf,
    sync::Once,
};

use dioxus::logger::tracing;

/// The app's data folder, which `window.json` and the rest are in too.
pub fn dir() -> Option<PathBuf> {
    Some(dirs::data_local_dir()?.join("sandhouse"))
}

/// Where the log is.
pub fn path() -> Option<PathBuf> {
    Some(dir()?.join("update.log"))
}

/// What the app logs right before handing over to an installer (followed
/// by the version): the errors after the last one are that update's.
pub const HANDOVER: &str = "installing ";
/// What the helper script starts its messages with.
const HELPER: &str = "helper: ";

/// Past this, the log is cut to its last `KEEP` bytes on the next launch.
const MAX: u64 = 512 * 1024;
const KEEP: usize = 256 * 1024;

pub fn info(message: impl AsRef<str>) {
    tracing::info!("update: {}", message.as_ref());
    write("INFO", message.as_ref());
}

pub fn warn(message: impl AsRef<str>) {
    tracing::warn!("update: {}", message.as_ref());
    write("WARN", message.as_ref());
}

pub fn error(message: impl AsRef<str>) {
    tracing::error!("update: {}", message.as_ref());
    write("ERROR", message.as_ref());
}

/// The whole log, or nothing if there isn't one.
pub fn read() -> String {
    path()
        .and_then(|path| fs::read(path).ok())
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default()
}

/// Best effort: an update never fails for want of its log.
fn write(level: &str, message: &str) {
    let Some(path) = path() else { return };
    static TRIM: Once = Once::new();
    TRIM.call_once(|| trim(&path));
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let line = line(&chrono::Utc::now(), level, message);
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = file.write_all(line.as_bytes());
    }
}

fn line(time: &chrono::DateTime<chrono::Utc>, level: &str, message: &str) -> String {
    // One line each, whatever the message has in it.
    let message = message.replace(['\r', '\n'], " ");
    format!("{} {level} {message}\n", time.format("%Y-%m-%dT%H:%M:%SZ"))
}

/// Keeps the log's last `KEEP` bytes, from the start of a line, once it's
/// past `MAX`.
fn trim(path: &std::path::Path) {
    if !fs::metadata(path).is_ok_and(|meta| meta.len() > MAX) {
        return;
    }
    let Ok(bytes) = fs::read(path) else { return };
    let tail = &bytes[bytes.len().saturating_sub(KEEP)..];
    let start = tail.iter().position(|&byte| byte == b'\n').map_or(0, |at| at + 1);
    let _ = fs::write(path, &tail[start..]);
}

/// A line's level and message.
fn parse(line: &str) -> Option<(&str, &str)> {
    let line = line.trim_start_matches('\u{feff}').trim_end();
    let (_time, rest) = line.split_once(' ')?;
    let (level, message) = rest.split_once(' ')?;
    matches!(level, "INFO" | "WARN" | "ERROR").then_some((level, message))
}

/// The last error logged since the app last handed over to an installer
/// (`HANDOVER`): what went wrong with that update, as far as anything
/// said. `None` without a handover, or without an error after it.
pub fn last_error(log: &str) -> Option<String> {
    let lines: Vec<_> = log.lines().filter_map(parse).collect();
    let handover = lines.iter().rposition(|(level, message)| *level == "INFO" && message.starts_with(HANDOVER))?;
    lines[handover + 1..]
        .iter()
        .rev()
        .find(|(level, _)| *level == "ERROR")
        .map(|(_, message)| message.strip_prefix(HELPER).unwrap_or(message).to_owned())
}

#[cfg(test)]
mod tests {
    use super::{last_error, line, parse};

    #[test]
    fn lines_are_one_line_each() {
        let time = chrono::DateTime::parse_from_rfc3339("2026-11-10T09:08:07Z").unwrap().to_utc();
        assert_eq!(line(&time, "ERROR", "two\r\nlines"), "2026-11-10T09:08:07Z ERROR two  lines\n");
        assert_eq!(parse("2026-11-10T09:08:07Z ERROR two  lines"), Some(("ERROR", "two  lines")));
    }

    #[test]
    fn reads_the_helpers_lines_too() {
        // As PowerShell writes them: CRLF, and a BOM if it made the file.
        assert_eq!(parse("\u{feff}2026-11-10T09:08:07Z INFO helper: waiting\r"), Some(("INFO", "helper: waiting")));
        assert_eq!(parse("not a log line"), None);
        assert_eq!(parse("2026-11-10T09:08:07Z DEBUG something"), None);
    }

    #[test]
    fn finds_the_last_updates_error() {
        let log = "\
2026-11-01T10:00:00Z INFO installing 0.4.2 (windows-x86_64-nsis)
2026-11-01T10:00:05Z ERROR helper: the installer failed (exit code 2)
2026-11-10T10:00:00Z INFO checking for a newer version
2026-11-10T10:00:01Z ERROR checking: connection refused
2026-11-10T10:01:00Z INFO installing 0.4.4 (windows-x86_64-nsis)
2026-11-10T10:01:01Z INFO helper: waiting for SandHouse (pid 42) to quit
2026-11-10T10:01:04Z ERROR helper: the installer failed (exit code 1)
2026-11-10T10:01:05Z ERROR helper: couldn't start SandHouse: access denied
2026-11-10T10:01:06Z INFO helper: starting SandHouse
";
        assert_eq!(last_error(log).as_deref(), Some("couldn't start SandHouse: access denied"));
    }

    #[test]
    fn no_error_without_one_after_the_handover() {
        let earlier = "\
2026-11-01T10:00:00Z ERROR checking: offline
2026-11-10T10:01:00Z INFO installing 0.4.4 (macos-aarch64-app)
2026-11-10T10:01:02Z INFO starting it
";
        assert_eq!(last_error(earlier), None);
        assert_eq!(last_error("2026-11-01T10:00:00Z ERROR checking: offline\n"), None);
        assert_eq!(last_error(""), None);
    }
}
