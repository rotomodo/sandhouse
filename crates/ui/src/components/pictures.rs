//! Where pictures added in the editor (`/image`) are kept: the page, work
//! item or deck whose text is being edited. Its page provides one
//! (`use_pictures`) and the editor offers `/image` only under one. Every
//! way of keeping a picture ends in `actions::images::upload` on the server
//! (redrawn, shown to the board's members), which MCP's `upload_image`
//! uses too.

use dioxus::{html::FileData, prelude::*};
use uuid::Uuid;

use models::{post::POST_IMAGE_MAX_BYTES, study::card_image_size};

use crate::error_text;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PictureTarget {
    Page {
        board: Uuid,
        page: Uuid,
    },
    WorkItem {
        board: Uuid,
        number: i32,
    },
    /// A deck's cards.
    Deck {
        board: Uuid,
        deck: Uuid,
    },
}

impl PictureTarget {
    /// Uploads `file` and returns its address for `![](…)` and its size as
    /// it's kept, if its header says (`picture_markdown`), or what to tell
    /// the person.
    pub async fn upload(self, file: FileData) -> Result<(String, Option<(u32, u32)>), String> {
        if file.size() > POST_IMAGE_MAX_BYTES as u64 {
            let mb = POST_IMAGE_MAX_BYTES / (1024 * 1024);
            return Err(format!("That file is too big; pictures can be up to {mb} MB"));
        }
        let size =
            file.read_bytes().await.ok().and_then(|bytes| imagesize::blob_size(&bytes).ok()).and_then(|size| {
                Some(card_image_size(u32::try_from(size.width).ok()?, u32::try_from(size.height).ok()?))
            });
        let uploaded = match self {
            PictureTarget::Page { board, page } => api::images::upload_page_image(board, page, file.into()).await,
            PictureTarget::WorkItem { board, number } => {
                api::images::upload_work_item_image(board, number, file.into()).await
            }
            PictureTarget::Deck { board, deck } => api::study::upload_card_image(board, deck, file.into()).await,
        };
        uploaded.map(|url| (url, size)).map_err(|err| format!("Couldn't add the picture: {}", error_text(&err)))
    }
}

/// Provides where `/image` keeps pictures to the editors under this
/// component.
pub fn use_pictures(target: PictureTarget) -> PictureTarget {
    use_context_provider(|| target)
}

/// The Markdown for a picture at `url`, named by its file and with its
/// size (`models::files::picture_markdown`: `![photo.jpg|800x600](…)`).
pub use models::files::picture_markdown;
