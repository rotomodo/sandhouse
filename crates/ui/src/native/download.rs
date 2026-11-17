//! Downloads in the apps (`components::download` is what pages call). The
//! web views won't save a file themselves: WKWebView cancels a download
//! unless the app takes it, Dioxus gives no way to, and the desktop's
//! navigation guard turns away links to `/api/...`. So the file is fetched
//! here, signed in, and then:
//!
//! - **The desktop**: saved to the Downloads folder, under a name that's
//!   free ("notes (1).pdf"), and shown in the file manager.
//! - **iOS**: saved to the app's temporary folder and offered in the share
//!   sheet (Save to Files, AirDrop, Mail…).
//!
//! `open` is for looking at a file rather than keeping it (a channel's
//! picture at full size): the desktop opens it in the system's viewer from
//! a folder of the app's own, which is tidied as it goes.

use std::{
    fs::{File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use dioxus::fullstack::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};

use super::server_url;

const UNREACHABLE: &str = "Couldn't reach the server. Check your connection and try again";

/// How long a file opened to look at is kept.
const OPENED_FOR: Duration = Duration::from_secs(24 * 60 * 60);

/// What to do with a file once it's on the device.
#[derive(Clone, Copy)]
enum Then {
    /// Keep it in Downloads, and show it there.
    Keep,
    /// Open it in the system's viewer.
    Open,
}

/// Downloads `href` (`/api/...`, or the same on the server's full address)
/// and keeps it: named as the server says, else `name`. The error is the
/// server's, or why it couldn't be fetched or saved.
pub async fn download(href: &str, name: &str) -> Result<(), String> {
    let (name, _, bytes) = fetch(href, name).await?;
    finish(Then::Keep, name, bytes).await
}

/// Keeps `bytes` made in the page (a diagram's SVG) as `name`.
pub async fn save(name: &str, bytes: Vec<u8>) -> Result<(), String> {
    finish(Then::Keep, name.to_owned(), bytes).await
}

/// Fetches `href` and opens it in the system's viewer, if it's a picture;
/// anything else is kept, as `download` does.
///
/// The system picks what opens a file by its name, which the person who
/// sent it chose ("photo.exe", "photo.desktop"), so only a picture by the
/// server's type is opened, and always under that type's extension.
pub async fn open(href: &str, name: &str) -> Result<(), String> {
    let (name, content_type, bytes) = fetch(href, name).await?;
    match content_type.as_deref().and_then(picture_extension) {
        Some(ext) => finish(Then::Open, with_extension(&name, ext), bytes).await,
        None => finish(Then::Keep, name, bytes).await,
    }
}

/// The extension for a picture type the system's viewer opens, or `None`
/// for anything else.
fn picture_extension(content_type: &str) -> Option<&'static str> {
    let mime = content_type.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
    match mime.as_str() {
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        "image/gif" => Some("gif"),
        "image/webp" => Some("webp"),
        _ => None,
    }
}

/// `name` ending in `.ext`: its own extension if it's that already, else
/// `ext` in its place.
fn with_extension(name: &str, ext: &str) -> String {
    let stem = match name.rsplit_once('.') {
        Some((stem, own)) if !stem.is_empty() => {
            let same = own.eq_ignore_ascii_case(ext) || (ext == "jpg" && own.eq_ignore_ascii_case("jpeg"));
            if same {
                return name.to_owned();
            }
            stem
        }
        _ => name,
    };
    format!("{stem}.{ext}")
}

/// The file's name, type and contents. Only ever from the server: the
/// session goes with the request.
async fn fetch(href: &str, name: &str) -> Result<(String, Option<String>, Vec<u8>), String> {
    let path = href.strip_prefix(server_url()).unwrap_or(href);
    if !path.starts_with('/') || path.starts_with("//") {
        return Err("That file isn't on SandHouse".into());
    }
    let response = super::get(path).await.map_err(|_| UNREACHABLE.to_owned())?;
    let status = response.status();
    let named =
        response.headers().get(CONTENT_DISPOSITION).and_then(|value| value.to_str().ok()).and_then(file_name_in);
    let content_type = response.headers().get(CONTENT_TYPE).and_then(|value| value.to_str().ok()).map(str::to_owned);
    let body = response.bytes().await.map_err(|_| UNREACHABLE.to_owned())?;
    if !status.is_success() {
        return Err(error_in(&body).unwrap_or_else(|| format!("Couldn't download it ({})", status.as_u16())));
    }
    Ok((named.unwrap_or_else(|| name.to_owned()), content_type, body.to_vec()))
}

/// The server's `{"error": "…"}`, if that's what it sent.
fn error_in(body: &[u8]) -> Option<String> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    let message = value.get("error")?.as_str()?.trim();
    (!message.is_empty()).then(|| message.to_owned())
}

/// Writes the file, off the UI thread, then shows it.
async fn finish(then: Then, name: String, bytes: Vec<u8>) -> Result<(), String> {
    let written = tokio::task::spawn_blocking(move || write(then, &name, &bytes))
        .await
        .map_err(|_| "Couldn't save it".to_owned())?;
    let path = written.map_err(|err| format!("Couldn't save it: {err}"))?;
    show(then, &path)
}

/// Writes `bytes` into the folder `then` wants, as `name` or the first
/// free name after it.
fn write(then: Then, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    let dir = folder(then);
    std::fs::create_dir_all(&dir)?;
    if matches!(then, Then::Open) {
        tidy(&dir);
    }
    let (path, mut file) = create_free(&dir, &safe_name(name))?;
    if let Err(err) = file.write_all(bytes) {
        drop(file);
        let _ = std::fs::remove_file(&path);
        return Err(err);
    }
    Ok(path)
}

fn folder(then: Then) -> PathBuf {
    // iOS keeps nothing: the share sheet takes it from here.
    if cfg!(target_os = "ios") {
        return std::env::temp_dir().join("sandhouse-downloads");
    }
    match then {
        Then::Keep => dirs::download_dir()
            .or_else(|| dirs::home_dir().map(|home| home.join("Downloads")))
            .unwrap_or_else(std::env::temp_dir),
        Then::Open => dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("sandhouse").join("opened"),
    }
}

/// Forgets files opened more than a day ago.
fn tidy(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let Some(before) = SystemTime::now().checked_sub(OPENED_FOR) else { return };
    for entry in entries.flatten() {
        let old = entry.metadata().and_then(|meta| meta.modified()).is_ok_and(|at| at < before);
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Makes `name` in `dir`, or "name (1)", "name (2)"… if it's taken: never
/// over a file that's there.
fn create_free(dir: &Path, name: &str) -> io::Result<(PathBuf, File)> {
    for n in 0..1000 {
        let path = dir.join(numbered(name, n));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::other("too many files with that name"))
}

/// `name` with " (n)" before its extension; `name` itself for 0.
fn numbered(name: &str, n: u32) -> String {
    if n == 0 {
        return name.to_owned();
    }
    match name.rfind('.') {
        Some(dot) if dot > 0 => format!("{} ({n}){}", &name[..dot], &name[dot..]),
        _ => format!("{name} ({n})"),
    }
}

/// The most of a name kept, in characters.
const MAX_NAME: usize = 200;

/// A name any of the systems can keep: no folders, nothing Windows refuses,
/// not hidden, not one of Windows' device names, and not empty.
fn safe_name(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = name
        .chars()
        .map(|c| if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') { '_' } else { c })
        .collect();
    let mut name = name.trim_matches(|c: char| c == '.' || c.is_whitespace()).to_owned();
    if name.chars().count() > MAX_NAME {
        let ext = name.rfind('.').map(|dot| name[dot..].to_owned()).filter(|ext| ext.chars().count() <= 16);
        let ext = ext.unwrap_or_default();
        let keep = MAX_NAME - ext.chars().count();
        name = name.chars().take(keep).collect::<String>().trim_end().to_owned() + &ext;
    }
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    if reserved {
        name.insert(0, '_');
    }
    if name.is_empty() { "download".to_owned() } else { name }
}

/// The file name in a `Content-Disposition` header: `filename*`'s
/// (RFC 5987, UTF-8) if it has one, else `filename`'s.
fn file_name_in(header: &str) -> Option<String> {
    let mut plain = None;
    for part in header.split(';') {
        let Some((key, value)) = part.split_once('=') else { continue };
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "filename*" => {
                let mut pieces = value.splitn(3, '\'');
                if let (Some(charset), Some(_language), Some(encoded)) = (pieces.next(), pieces.next(), pieces.next())
                    && charset.eq_ignore_ascii_case("utf-8")
                    && let Some(name) = percent_decode(encoded).filter(|name| !name.is_empty())
                {
                    return Some(name);
                }
            }
            "filename" => {
                let name = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(value);
                plain = Some(name.replace("\\\"", "\"").replace("\\\\", "\\"));
            }
            _ => {}
        }
    }
    plain.filter(|name| !name.is_empty())
}

/// `%xx`s as bytes, read as UTF-8.
pub(super) fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The share sheet, with the file in it.
#[cfg(target_os = "ios")]
fn show(_then: Then, path: &Path) -> Result<(), String> {
    super::share::show_file(path, None).map_err(|err| format!("Couldn't share it: {err}"))
}

/// Shows the file in the file manager, or opens it. Neither is worth an
/// error: the file's saved either way.
#[cfg(not(target_os = "ios"))]
fn show(then: Then, path: &Path) -> Result<(), String> {
    let path = path.to_owned();
    // Waited for on a thread of its own, so nothing's left behind.
    std::thread::spawn(move || {
        let shown = match then {
            Then::Keep => reveal(&path),
            Then::Open => open_with_system(&path),
        };
        if let Err(err) = shown {
            dioxus::logger::tracing::warn!("showing {}: {err}", path.display());
        }
    });
    Ok(())
}

#[cfg(target_os = "macos")]
fn reveal(path: &Path) -> io::Result<()> {
    std::process::Command::new("open").arg("-R").arg(path).status().map(drop)
}

#[cfg(target_os = "macos")]
fn open_with_system(path: &Path) -> io::Result<()> {
    std::process::Command::new("open").arg(path).status().map(drop)
}

/// Explorer wants `/select,"path"` as one argument, quoted inside, which
/// Rust's own quoting wouldn't give. Windows paths can't hold `"`.
#[cfg(windows)]
fn reveal(path: &Path) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("explorer").raw_arg(format!("/select,\"{}\"", path.display())).status().map(drop)
}

#[cfg(windows)]
fn open_with_system(path: &Path) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("explorer").raw_arg(format!("\"{}\"", path.display())).status().map(drop)
}

/// The file manager's `ShowItems` (Nautilus, Dolphin, Nemo…), through
/// glib's `gdbus`, which comes with GTK; else the folder, opened.
#[cfg(target_os = "linux")]
fn reveal(path: &Path) -> io::Result<()> {
    if let Ok(uri) = url::Url::from_file_path(path) {
        // Percent-encoded, so no `"` to break the GVariant string.
        let items = format!("[\"{uri}\"]");
        let shown = std::process::Command::new("gdbus")
            .args(["call", "--session", "--dest", "org.freedesktop.FileManager1"])
            .args(["--object-path", "/org/freedesktop/FileManager1"])
            .args(["--method", "org.freedesktop.FileManager1.ShowItems", &items, ""])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        if shown.is_ok_and(|status| status.success()) {
            return Ok(());
        }
    }
    open_with_system(path.parent().unwrap_or(path))
}

#[cfg(target_os = "linux")]
fn open_with_system(path: &Path) -> io::Result<()> {
    std::process::Command::new("xdg-open").arg(path).status().map(drop)
}

#[cfg(not(any(target_os = "macos", target_os = "ios", windows, target_os = "linux")))]
fn reveal(_path: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(not(any(target_os = "macos", target_os = "ios", windows, target_os = "linux")))]
fn open_with_system(_path: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pictures_open_and_by_their_type() {
        assert_eq!(picture_extension("image/png"), Some("png"));
        assert_eq!(picture_extension("Image/JPEG; charset=binary"), Some("jpg"));
        assert_eq!(picture_extension("image/svg+xml"), None);
        assert_eq!(picture_extension("application/octet-stream"), None);
        assert_eq!(with_extension("photo.png", "png"), "photo.png");
        assert_eq!(with_extension("photo.JPEG", "jpg"), "photo.JPEG");
        assert_eq!(with_extension("photo.exe", "png"), "photo.png");
        assert_eq!(with_extension("photo.desktop", "webp"), "photo.webp");
        assert_eq!(with_extension("photo", "gif"), "photo.gif");
        assert_eq!(with_extension(".bashrc", "png"), ".bashrc.png");
    }

    #[test]
    fn taken_names_get_a_number() {
        assert_eq!(numbered("notes.pdf", 0), "notes.pdf");
        assert_eq!(numbered("notes.pdf", 1), "notes (1).pdf");
        assert_eq!(numbered("archive.tar.gz", 2), "archive.tar (2).gz");
        assert_eq!(numbered("README", 3), "README (3)");
        assert_eq!(numbered(".env", 1), ".env (1)");
    }

    #[test]
    fn never_writes_over_a_file() {
        let dir = std::env::temp_dir().join(format!("sandhouse-download-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let (first, _) = create_free(&dir, "a.txt").unwrap();
        let (second, _) = create_free(&dir, "a.txt").unwrap();
        assert_eq!(first.file_name().unwrap(), "a.txt");
        assert_eq!(second.file_name().unwrap(), "a (1).txt");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn names_are_safe_everywhere() {
        assert_eq!(safe_name("report.pdf"), "report.pdf");
        assert_eq!(safe_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_name("C:\\Users\\x\\a.txt"), "a.txt");
        assert_eq!(safe_name("a: \"b\"?.txt"), "a_ _b__.txt");
        assert_eq!(safe_name(".hidden"), "hidden");
        assert_eq!(safe_name("name. "), "name");
        assert_eq!(safe_name("CON.txt"), "_CON.txt");
        assert_eq!(safe_name("com1"), "_com1");
        assert_eq!(safe_name("console.txt"), "console.txt");
        assert_eq!(safe_name("  "), "download");
        let long = format!("{}.pdf", "x".repeat(300));
        assert_eq!(safe_name(&long).chars().count(), MAX_NAME);
        assert!(safe_name(&long).ends_with(".pdf"));
    }

    #[test]
    fn reads_content_disposition() {
        assert_eq!(
            file_name_in(
                "attachment; filename=\"rapport _final_ _.pdf\"; filename*=UTF-8''rapport%20%22final%22%20%C3%A9.pdf"
            )
            .as_deref(),
            Some("rapport \"final\" é.pdf")
        );
        assert_eq!(file_name_in("inline; filename=\"a b.png\"").as_deref(), Some("a b.png"));
        assert_eq!(file_name_in("attachment; filename=plain.txt").as_deref(), Some("plain.txt"));
        assert_eq!(file_name_in("attachment; filename=\"x.pdf\"; filename*=utf-8''%ZZ").as_deref(), Some("x.pdf"));
        assert_eq!(file_name_in("attachment"), None);
        assert_eq!(file_name_in("attachment; filename=\"\""), None);
    }

    #[test]
    fn reads_the_servers_error() {
        assert_eq!(error_in(br#"{"error":"not found"}"#).as_deref(), Some("not found"));
        assert_eq!(error_in(b"<html>Bad gateway</html>"), None);
        assert_eq!(error_in(br#"{"error":" "}"#), None);
    }
}
