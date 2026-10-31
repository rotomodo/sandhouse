//! Where pictures added in the editor (`/image`) are kept: the page, work
//! item or deck whose text is being edited. Its page provides one
//! (`use_pictures`) and the editor offers `/image` only under one. Every
//! way of keeping a picture ends in `actions::images::upload` on the server
//! (redrawn, shown to the board's members), which MCP's `upload_image`
//! uses too.

use dioxus::{html::FileData, prelude::*};
use uuid::Uuid;

use models::post::POST_IMAGE_MAX_BYTES;

use crate::error_text;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PictureTarget {
    Page { board: Uuid, page: Uuid },
    WorkItem { board: Uuid, number: i32 },
    /// A deck's cards.
    Deck { board: Uuid, deck: Uuid },
}

impl PictureTarget {
    /// Uploads `file` and returns its address for `![](…)`, or what to tell
    /// the person.
    pub async fn upload(self, file: FileData) -> Result<String, String> {
        if file.size() > POST_IMAGE_MAX_BYTES as u64 {
            let mb = POST_IMAGE_MAX_BYTES / (1024 * 1024);
            return Err(format!("That file is too big; pictures can be up to {mb} MB"));
        }
        let uploaded = match self {
            PictureTarget::Page { board, page } => api::images::upload_page_image(board, page, file.into()).await,
            PictureTarget::WorkItem { board, number } => {
                api::images::upload_work_item_image(board, number, file.into()).await
            }
            PictureTarget::Deck { board, deck } => api::study::upload_card_image(board, deck, file.into()).await,
        };
        uploaded.map_err(|err| format!("Couldn't add the picture: {}", error_text(&err)))
    }
}

/// Provides where `/image` keeps pictures to the editors under this
/// component.
pub fn use_pictures(target: PictureTarget) -> PictureTarget {
    use_context_provider(|| target)
}

/// The Markdown for a picture at `url`, its alt text the file's name
/// without its extension (and nothing that would end the brackets).
pub fn picture_markdown(file_name: &str, url: &str) -> String {
    let stem = file_name.rsplit_once('.').map_or(file_name, |(stem, _)| stem);
    let alt: String = stem.chars().map(|c| if matches!(c, '[' | ']') || c.is_control() { ' ' } else { c }).collect();
    let alt = alt.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("![{alt}]({url})")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alt_text_is_the_file_name() {
        assert_eq!(picture_markdown("Big plan [v2].final.png", "/api/card-images/x"), "![Big plan v2 .final](/api/card-images/x)");
        assert_eq!(picture_markdown("photo", "/u"), "![photo](/u)");
    }
}
