//! The tabs, kept between launches in `tabs.json` beside `window.json`:
//! whose they are, each one's page and name, which was open, and whether
//! the names were showing. Not their Back and Forward.

use std::{path::PathBuf, sync::Mutex};

use dioxus::logger::tracing;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Saved {
    /// Whose tabs: someone else signing in on this computer starts afresh.
    pub user: Uuid,
    pub tabs: Vec<SavedTab>,
    /// Which of `tabs` was open.
    pub active: usize,
    #[serde(default)]
    pub wide: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct SavedTab {
    pub path: String,
    #[serde(default)]
    pub title: String,
}

fn path() -> Option<PathBuf> {
    Some(dirs::data_local_dir()?.join("sandhouse").join("tabs.json"))
}

pub(super) fn load() -> Option<Saved> {
    serde_json::from_str(&std::fs::read_to_string(path()?).ok()?).ok()
}

/// What was written last, so following a link that changes nothing saved
/// (a page's own redirect, say) doesn't write the file again.
static WRITTEN: Mutex<Option<Saved>> = Mutex::new(None);

/// Writes them, unless they're what was written last.
pub(super) fn store(saved: &Saved) {
    let mut written = WRITTEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if written.as_ref() == Some(saved) {
        return;
    }
    match write(saved) {
        Ok(()) => *written = Some(saved.clone()),
        Err(err) => tracing::warn!("saving the tabs: {err}"),
    }
}

fn write(saved: &Saved) -> std::io::Result<()> {
    let path = path().ok_or_else(|| std::io::Error::other("no data folder"))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, serde_json::to_string(saved).map_err(std::io::Error::other)?)
}
