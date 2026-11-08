//! What the desktop app's page does that desktop apps do, and that a web
//! view in a window doesn't by itself:
//!
//! - **The right-click menu** in text fields and on selected text (cut,
//!   copy, paste, spelling). Dioxus turns the menu off everywhere in
//!   release builds, for its Reload and Inspect items; it stays off
//!   elsewhere, where the board's own menus are.
//! - **Zoom**: Ctrl (Cmd on the Mac) with +, - and 0, kept between launches.
//!   Not when the page took the key itself (the diagram editor zooms its
//!   canvas with the same keys).
//! - **Back and forward**: the mouse's side buttons, and Alt+Left / Right
//!   (Cmd+[ / ] on the Mac), outside text fields.
//! - **Files dropped where nothing takes them** don't open in place of the
//!   app (a web view would, with no way back). On Windows the page also
//!   reads dropped files itself (`dropped_files`): Dioxus's own drop
//!   handler, which would, is off there (`window::config`), as it stops
//!   the page's drag and drop (cards, the page tree).
//! - **The window's color at launch**: the page's from last time, so a dark
//!   theme doesn't open on a white window (`background`).
//!
//! Zoom and that color are kept in `view.json`, beside `window.json`.

use std::{path::PathBuf, sync::Mutex};

use dioxus::desktop::window;
use dioxus::html::FileData;
use dioxus::prelude::*;
use serde::{Deserialize, Serialize};

/// Installed once; it talks back through `dioxus.send`.
const PAGE_JS: &str = r##"
if (!window.__sandhouseDesktop) {
  window.__sandhouseDesktop = true;
  const mac = navigator.platform.startsWith("Mac");
  const fields = "input:not([type=checkbox]):not([type=radio]):not([type=button]):not([type=submit])"
    + ":not([type=reset]):not([type=range]):not([type=color]):not([type=file]):not([type=image]),"
    + " textarea, [contenteditable]:not([contenteditable=false])";
  const element = (target) => target instanceof Element ? target : target?.parentElement ?? null;
  const inField = (target) => !!element(target)?.closest(fields);

  // Before Dioxus's own listener (on the document), which would block it.
  window.addEventListener("contextmenu", (event) => {
    const target = element(event.target);
    const selection = window.getSelection();
    const onSelection = !!target && !!selection && !selection.isCollapsed && selection.containsNode(target, true);
    if (inField(target) || onSelection) event.stopImmediatePropagation();
  }, true);

  window.addEventListener("keydown", (event) => {
    if (event.defaultPrevented || event.isComposing) return;
    const command = mac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
    if (command && !event.altKey) {
      const zoom = { "=": "zoom-in", "+": "zoom-in", "-": "zoom-out", "0": "zoom-reset" }[event.key];
      if (zoom) {
        event.preventDefault();
        dioxus.send({ do: zoom });
        return;
      }
    }
    if (inField(event.target)) return;
    const plainAlt = event.altKey && !event.ctrlKey && !event.metaKey && !event.shiftKey;
    const back = mac ? command && !event.shiftKey && event.key === "[" : plainAlt && event.key === "ArrowLeft";
    const forward = mac ? command && !event.shiftKey && event.key === "]" : plainAlt && event.key === "ArrowRight";
    if (back || forward) {
      event.preventDefault();
      dioxus.send({ do: back ? "back" : "forward" });
    }
  });

  // The mouse's side buttons (3 and 4 to the page).
  window.addEventListener("mouseup", (event) => {
    if (event.button !== 3 && event.button !== 4) return;
    event.preventDefault();
    dioxus.send({ do: event.button === 3 ? "back" : "forward" });
  });

  // A file dropped on the page, where nothing took it, would open in its
  // place. Last (bubbling, on the window), so the places that take files
  // have had theirs.
  const hasFiles = (event) => Array.from(event.dataTransfer?.types ?? []).includes("Files");
  window.addEventListener("dragover", (event) => { if (hasFiles(event)) event.preventDefault(); });
  window.addEventListener("drop", (event) => { if (hasFiles(event)) event.preventDefault(); });
  // First, kept for `dropped_files`: emptied by every drop, so a drop
  // without files never finds an earlier one's.
  window.addEventListener("drop", (event) => {
    window.__sandhouseDropped = hasFiles(event) ? Array.from(event.dataTransfer.files) : [];
  }, true);

  // The page's background, as it's drawn, for the window at the next
  // launch. Any CSS color, made plain by a canvas.
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 1;
  const paint = canvas.getContext("2d", { willReadFrequently: true });
  let sent = "";
  const background = () => {
    for (const el of [document.querySelector(".app"), document.body, document.documentElement]) {
      if (!el) continue;
      const color = getComputedStyle(el).backgroundColor;
      if (!color || color === "transparent" || color === "rgba(0, 0, 0, 0)") continue;
      paint.clearRect(0, 0, 1, 1);
      paint.fillStyle = "#000";
      paint.fillStyle = color;
      paint.fillRect(0, 0, 1, 1);
      const [r, g, b, a] = paint.getImageData(0, 0, 1, 1).data;
      if (a < 255) continue;
      const rgb = [r, g, b];
      if (rgb.join() !== sent) {
        sent = rgb.join();
        dioxus.send({ do: "background", rgb });
      }
      return;
    }
  };
  background();
  setInterval(background, 3000);
}
"##;

/// What the page asks for.
#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case")]
enum Ask {
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Back,
    Forward,
    Background { rgb: [u8; 3] },
}

/// Kept between launches, in `view.json`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
struct View {
    #[serde(default)]
    zoom: Option<f64>,
    #[serde(default)]
    background: Option<[u8; 3]>,
}

static VIEW: Mutex<Option<View>> = Mutex::new(None);

/// What's kept, read from the file the first time.
fn view() -> View {
    let mut view = VIEW.lock().unwrap();
    *view.get_or_insert_with(|| load().unwrap_or_default())
}

fn change(change: impl FnOnce(&mut View)) -> View {
    let mut kept = VIEW.lock().unwrap();
    let view = kept.get_or_insert_with(|| load().unwrap_or_default());
    let before = *view;
    change(view);
    if *view != before
        && let Err(err) = save(view)
    {
        eprintln!("sandhouse: saving the view: {err}");
    }
    *view
}

/// The page's background from last time, for the window and web view to
/// open with (`window::config`).
pub fn background() -> Option<(u8, u8, u8, u8)> {
    view().background.map(|[r, g, b]| (r, g, b, 255))
}

/// Puts the page's ways in, and the zoom from last time. Once, at the
/// app's root.
pub fn use_desktop_page() {
    use_hook(|| {
        let zoom = view().zoom.unwrap_or(1.0);
        if zoom != 1.0 {
            set_zoom(zoom);
        }
    });
    use_future(|| async {
        let mut page = document::eval(PAGE_JS);
        while let Ok(ask) = page.recv::<Ask>().await {
            match ask {
                Ask::ZoomIn => zoom_by(1),
                Ask::ZoomOut => zoom_by(-1),
                Ask::ZoomReset => zoom_to(1.0),
                Ask::Back => {
                    if navigator().can_go_back() {
                        crate::history::go_back();
                    }
                }
                Ask::Forward => {
                    if navigator().can_go_forward() {
                        navigator().go_forward();
                    }
                }
                Ask::Background { rgb } => {
                    change(|view| view.background = Some(rgb));
                }
            }
        }
    });
}

/// The zoom levels, as browsers have them.
const ZOOMS: [f64; 11] = [0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];

/// The level `steps` from `now` (up or down), staying within `ZOOMS`.
fn step(now: f64, steps: i32) -> f64 {
    // The nearest level, for one that isn't (an old file, say).
    let at = ZOOMS
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| (*a - now).abs().total_cmp(&(*b - now).abs()))
        .map_or(5, |(i, _)| i) as i32;
    ZOOMS[(at + steps).clamp(0, ZOOMS.len() as i32 - 1) as usize]
}

fn zoom_by(steps: i32) {
    zoom_to(step(view().zoom.unwrap_or(1.0), steps));
}

fn zoom_to(zoom: f64) {
    set_zoom(zoom);
    change(|view| view.zoom = (zoom != 1.0).then_some(zoom));
}

fn set_zoom(zoom: f64) {
    if let Err(err) = window().webview.zoom(zoom) {
        eprintln!("sandhouse: zooming: {err}");
    }
}

/// The files of the last drop, read in the page: what
/// `components::take_dropped_files` hands on in the Windows app.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub async fn dropped_files() -> Vec<FileData> {
    const READ_JS: &str = r#"
const files = window.__sandhouseDropped ?? [];
window.__sandhouseDropped = [];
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
    let read = document::eval(READ_JS).join::<Vec<dropped::Read>>().await;
    match read {
        Ok(files) => files.into_iter().filter_map(dropped::Read::into_file).collect(),
        Err(err) => {
            eprintln!("sandhouse: reading dropped files: {err}");
            Vec::new()
        }
    }
}

/// A file read in the page, as Dioxus's `FileData`.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
mod dropped {
    use std::{any::Any, future::Future, path::PathBuf, pin::Pin};

    use base64::{Engine, engine::general_purpose::STANDARD};
    use dioxus::{
        core::CapturedError,
        html::{FileData, NativeFileData, bytes::Bytes},
    };
    use futures_util::Stream;
    use serde::Deserialize;

    /// As `dropped_files`' script sends it.
    #[derive(Deserialize)]
    pub struct Read {
        name: String,
        #[serde(rename = "type")]
        content_type: String,
        modified: f64,
        /// Base64.
        data: String,
    }

    impl Read {
        pub fn into_file(self) -> Option<FileData> {
            let bytes = STANDARD.decode(self.data.as_bytes()).ok()?;
            Some(FileData::new(Dropped {
                name: self.name,
                content_type: (!self.content_type.is_empty()).then_some(self.content_type),
                modified: self.modified.max(0.0) as u64,
                bytes: Bytes::from(bytes),
            }))
        }
    }

    struct Dropped {
        name: String,
        content_type: Option<String>,
        modified: u64,
        bytes: Bytes,
    }

    impl NativeFileData for Dropped {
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
}

fn path() -> Option<PathBuf> {
    Some(dirs::data_local_dir()?.join("sandhouse").join("view.json"))
}

fn load() -> Option<View> {
    let view: View = serde_json::from_str(&std::fs::read_to_string(path()?).ok()?).ok()?;
    // A zoom off the scale (a hand-edited file) goes back to the nearest.
    Some(View { zoom: view.zoom.filter(|zoom| zoom.is_finite()).map(|zoom| step(zoom, 0)), ..view })
}

fn save(view: &View) -> std::io::Result<()> {
    let path = path().ok_or_else(|| std::io::Error::other("no data folder"))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, serde_json::to_string(view).map_err(std::io::Error::other)?)
}

#[cfg(test)]
mod tests {
    use super::{Ask, step};

    #[test]
    fn zoom_steps_along_the_scale_and_stops_at_its_ends() {
        assert_eq!(step(1.0, 1), 1.1);
        assert_eq!(step(1.0, -1), 0.9);
        assert_eq!(step(2.0, 1), 2.0);
        assert_eq!(step(0.5, -3), 0.5);
        // Off the scale: from the nearest level.
        assert_eq!(step(1.3, 0), 1.25);
        assert_eq!(step(1.3, 1), 1.5);
    }

    #[test]
    fn reads_what_the_page_asks() {
        let ask: Ask = serde_json::from_str(r#"{"do":"zoom-in"}"#).unwrap();
        assert!(matches!(ask, Ask::ZoomIn));
        let ask: Ask = serde_json::from_str(r#"{"do":"background","rgb":[17,18,19]}"#).unwrap();
        assert!(matches!(ask, Ask::Background { rgb: [17, 18, 19] }));
    }
}
