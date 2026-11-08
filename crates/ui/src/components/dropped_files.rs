//! Files from outside the page: dropped on it from the file manager or
//! the desktop (`take_dropped_files`: the chat composer, a study card's
//! side), or picked in a file input (`take_picked_files`: everywhere one
//! is).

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

/// Hands the files picked in a file input (its `onchange`'s `event`) to
/// `take`.
///
/// The iOS app reads them from the page, after the event
/// (`native::page_files::picked`): Dioxus only knows their names there.
pub fn take_picked_files(event: &FormEvent, take: impl FnOnce(Vec<FileData>) + 'static) {
    #[cfg(target_os = "ios")]
    {
        let _ = event;
        spawn(async move {
            let files = crate::native::page_files::picked().await;
            if !files.is_empty() {
                take(files);
            }
        });
    }
    #[cfg(not(target_os = "ios"))]
    take(event.files());
}
