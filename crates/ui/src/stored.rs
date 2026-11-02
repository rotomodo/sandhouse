//! Small things kept on this device between visits, like which of the
//! board's side panel rows are open. Not for anything that has to reach the
//! server or other devices.
//!
//! In the browser, `localStorage`; it can come back empty (a private
//! window, cleared site data) and that's fine. In the apps, a file per key
//! in the app's data folder (`stored/` under `Application Support/sandhouse`
//! on Apple platforms, `~/.local/share/sandhouse` on Linux,
//! `%LOCALAPPDATA%\sandhouse` on Windows): the web view's own storage
//! isn't sure to outlast the app.
//!
//! Keys are short ASCII names, letters, digits, `-` and `.` (not first),
//! like `sandhouse.page-edits.<id>`; they're file names in the apps.

/// What's kept under `key`, if anything. Only in the browser or app, not
/// while rendering on the server: call it from an effect or event.
pub async fn load(key: &str) -> Option<String> {
    debug_assert!(valid(key), "{key}");
    imp::load(key).await
}

/// Keeps `value` under `key`, or with `None`, forgets it.
pub fn save(key: &str, value: Option<&str>) {
    debug_assert!(valid(key), "{key}");
    imp::save(key, value);
}

fn valid(key: &str) -> bool {
    !key.is_empty() && !key.starts_with('.') && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
}

#[cfg(not(feature = "native"))]
mod imp {
    use dioxus::prelude::*;

    // Through `dioxus.recv()`, so nothing needs escaping.
    const LOAD_JS: &str = r#"
const key = await dioxus.recv();
try { return localStorage.getItem(key); } catch (_) { return null; }
"#;
    const SAVE_JS: &str = r#"
const [key, value] = await dioxus.recv();
try {
  if (value === null) localStorage.removeItem(key);
  else localStorage.setItem(key, value);
} catch (_) {}
"#;

    pub async fn load(key: &str) -> Option<String> {
        let eval = document::eval(LOAD_JS);
        eval.send(key).ok()?;
        eval.join::<Option<String>>().await.ok().flatten()
    }

    pub fn save(key: &str, value: Option<&str>) {
        let _ = document::eval(SAVE_JS).send((key, value));
    }
}

#[cfg(feature = "native")]
mod imp {
    use std::path::PathBuf;

    fn path(key: &str) -> Option<PathBuf> {
        Some(dirs::data_local_dir()?.join("sandhouse").join("stored").join(key))
    }

    pub async fn load(key: &str) -> Option<String> {
        std::fs::read_to_string(path(key)?).ok()
    }

    pub fn save(key: &str, value: Option<&str>) {
        let Some(path) = path(key) else { return };
        let _ = match value {
            Some(value) => path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&path, value)),
            None => std::fs::remove_file(&path),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_plain() {
        assert!(valid("sidebar-open-3f2a9c1e-0000-4000-8000-000000000000"));
        assert!(valid("sandhouse.page-edits.3f2a9c1e-0000-4000-8000-000000000000"));
        assert!(!valid("") && !valid("../x") && !valid(".hidden") && !valid("a b") && !valid("a/b"));
    }
}
