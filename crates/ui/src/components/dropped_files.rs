//! Files dropped on the page from outside it (the file manager, the
//! desktop), for the places that take them: the chat composer, a study
//! card's side.

use dioxus::html::{FileData, HasFileData};
use dioxus::prelude::*;

/// Hands the files dropped in `event` to `take`, if any came from outside
/// the app; drags from inside it (a card, a page) have none.
///
/// The browser, the Mac and Linux know them at once. The Windows app reads
/// them from the page, after the event (`native::webview::dropped_files`):
/// Dioxus's own drop handler, which would have them, is off there, as it
/// stops the page's drag and drop.
pub fn take_dropped_files(event: &DragEvent, mut take: impl FnMut(Vec<FileData>) + 'static) {
    let files = event.files();
    if files.is_empty() {
        // There the page itself keeps them from opening (`native::webview`).
        #[cfg(all(feature = "desktop", target_os = "windows"))]
        spawn(async move {
            let files = crate::native::webview::dropped_files().await;
            if !files.is_empty() {
                take(files);
            }
        });
    } else {
        // Not opened in place of the page (the browser's default).
        event.prevent_default();
        take(files);
    }
}
