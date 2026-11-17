//! The tabs, kept between launches in `tabs.json` beside `window.json`:
//! whose they are, each one's page and name, which was open, and whether
//! the names were showing. Not their Back and Forward.

use std::sync::Mutex;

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

const FILE: &str = "tabs.json";

pub(super) fn load() -> Option<Saved> {
    crate::native::app_file::load(FILE)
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
    match crate::native::app_file::save(FILE, saved) {
        Ok(()) => *written = Some(saved.clone()),
        Err(err) => tracing::warn!("saving the tabs: {err}"),
    }
}
