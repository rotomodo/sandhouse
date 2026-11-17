//! The desktop app's data folder and the small JSON files it keeps there
//! between launches: where the window was (`window.json`), the zoom
//! (`view.json`), the tabs (`tabs.json`) and updating (`update.json`).

use std::{io, path::PathBuf};

use serde::{Serialize, de::DeserializeOwned};

/// The app's data folder: `sandhouse` in the system's local data folder.
pub fn dir() -> Option<PathBuf> {
    Some(dirs::data_local_dir()?.join("sandhouse"))
}

/// The file `name` in it.
pub fn path(name: &str) -> Option<PathBuf> {
    Some(dir()?.join(name))
}

/// What `name` holds; `None` if it's missing or isn't a `T`.
pub fn load<T: DeserializeOwned>(name: &str) -> Option<T> {
    serde_json::from_slice(&std::fs::read(path(name)?).ok()?).ok()
}

/// Writes `value` to `name`, making the folder first if need be.
pub fn save<T: Serialize>(name: &str, value: &T) -> io::Result<()> {
    let dir = dir().ok_or_else(|| io::Error::other("no data folder"))?;
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join(name), serde_json::to_vec(value).map_err(io::Error::other)?)
}
