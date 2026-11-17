//! Files the page holds that Dioxus can't hand over itself, read in the
//! page and brought across as `FileData`:
//!
//! - **Dropped on the Windows app** (`webview::dropped_files`): Dioxus's
//!   own drop handler is off there.
//! - **Picked on iOS** (`picked`): Dioxus stops every tap on a file input
//!   to show a file dialog from Rust, which it has for the desktops only;
//!   on iOS nothing opened. `use_ios_file_inputs` lets the web view's own
//!   picker (photos, the camera, Files) open instead, and keeps what's
//!   picked for `picked`, and for a form sent with them (`with_picked`).

use std::{any::Any, future::Future, path::PathBuf, pin::Pin};

use base64::{Engine, engine::general_purpose::STANDARD};
use dioxus::logger::tracing;
use dioxus::{
    core::CapturedError,
    html::{FileData, NativeFileData, bytes::Bytes},
    prelude::*,
};
use futures_util::Stream;
use serde::Deserialize;

/// Takes the files the page keeps in the global named (sent), leaving it
/// empty, and reads each.
const TAKE_JS: &str = r#"
const name = await dioxus.recv();
const files = window[name] ?? [];
window[name] = [];
const read = (file) => new Promise((resolve) => {
  const reader = new FileReader();
  reader.onload = () => resolve(String(reader.result).split(",")[1] ?? "");
  reader.onerror = () => resolve(null);
  reader.readAsDataURL(file);
});
const out = [];
for (const file of files) {
  const data = await read(file);
  if (data !== null) out.push({ name: file.name, type: file.type, modified: file.lastModified, data });
}
return out;
"#;

/// The files the page keeps in `global` (an array of `File`s), read.
#[cfg_attr(not(any(target_os = "ios", target_os = "windows")), allow(dead_code))]
pub(crate) async fn take(global: &str) -> Vec<FileData> {
    let script = document::eval(TAKE_JS);
    if script.send(global).is_err() {
        return Vec::new();
    }
    match script.join::<Vec<Read>>().await {
        Ok(files) => files.into_iter().filter_map(Read::into_file).collect(),
        Err(err) => {
            tracing::warn!("reading the page's files ({global}): {err}");
            Vec::new()
        }
    }
}

/// The files last picked in a file input, read: what
/// `components::take_picked_files` hands on in the iOS app.
#[cfg(target_os = "ios")]
pub(crate) async fn picked() -> Vec<FileData> {
    take("__sandhousePicked").await
}

/// `fields` (a form's, being sent) with each file in them swapped for the
/// one last picked of the same name, which can be read.
#[cfg(target_os = "ios")]
pub(crate) async fn with_picked(
    fields: Vec<(String, dioxus::html::FormValue)>,
) -> Vec<(String, dioxus::html::FormValue)> {
    use dioxus::html::FormValue;
    if !fields.iter().any(|(_, value)| matches!(value, FormValue::File(Some(_)))) {
        return fields;
    }
    let mut picked = picked().await;
    fields
        .into_iter()
        .map(|(name, value)| match value {
            FormValue::File(Some(file)) => {
                let read = picked.iter().position(|seen| seen.name() == file.name()).map(|at| picked.remove(at));
                (name, FormValue::File(Some(read.unwrap_or(file))))
            }
            value => (name, value),
        })
        .collect()
}

/// Lets file inputs open the web view's own picker, and keeps what's
/// picked for `picked`. Once, at the app's root.
#[cfg(target_os = "ios")]
pub fn use_ios_file_inputs() {
    // Both on the window, catching: before Dioxus's own click listener
    // (on the window, not catching), which would stop the tap. Not
    // stopped, the tap opens the picker as it would in Safari.
    const FILE_INPUTS_JS: &str = r#"
if (!window.__sandhouseFileInputs) {
  window.__sandhouseFileInputs = true;
  window.__sandhousePicked = [];
  const isFile = (target) => target instanceof HTMLInputElement && target.type === "file";
  window.addEventListener("click", (event) => {
    if (isFile(event.target)) event.stopImmediatePropagation();
  }, true);
  window.addEventListener("change", (event) => {
    if (isFile(event.target)) window.__sandhousePicked = Array.from(event.target.files ?? []);
  }, true);
}
"#;
    use_hook(|| {
        document::eval(FILE_INPUTS_JS);
    });
}

/// As `TAKE_JS` sends each file.
#[derive(Deserialize)]
struct Read {
    name: String,
    #[serde(rename = "type")]
    content_type: String,
    modified: f64,
    /// Base64.
    data: String,
}

impl Read {
    fn into_file(self) -> Option<FileData> {
        let bytes = STANDARD.decode(self.data.as_bytes()).ok()?;
        Some(FileData::new(PageFile {
            name: self.name,
            content_type: (!self.content_type.is_empty()).then_some(self.content_type),
            modified: self.modified.max(0.0) as u64,
            bytes: Bytes::from(bytes),
        }))
    }
}

struct PageFile {
    name: String,
    content_type: Option<String>,
    modified: u64,
    bytes: Bytes,
}

impl NativeFileData for PageFile {
    fn name(&self) -> String {
        self.name.clone()
    }

    fn size(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn last_modified(&self) -> u64 {
        self.modified
    }

    /// No path: it came from the page. Just the name.
    fn path(&self) -> PathBuf {
        PathBuf::from(&self.name)
    }

    fn content_type(&self) -> Option<String> {
        self.content_type.clone()
    }

    fn read_bytes(&self) -> Pin<Box<dyn Future<Output = Result<Bytes, CapturedError>> + 'static>> {
        let bytes = self.bytes.clone();
        Box::pin(async move { Ok(bytes) })
    }

    fn byte_stream(&self) -> Pin<Box<dyn Stream<Item = Result<Bytes, CapturedError>> + 'static + Send>> {
        Box::pin(futures_util::stream::once(std::future::ready(Ok(self.bytes.clone()))))
    }

    fn read_string(&self) -> Pin<Box<dyn Future<Output = Result<String, CapturedError>> + 'static>> {
        let text = String::from_utf8(self.bytes.to_vec());
        Box::pin(async move { text.map_err(CapturedError::from_display) })
    }

    fn inner(&self) -> &dyn Any {
        self
    }
}
