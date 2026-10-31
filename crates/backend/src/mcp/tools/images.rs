//! Pictures for Markdown: pages, wiki pages, work items, cards and slides.
//! The picture comes as base64 in the call (there's no fetching from an
//! address, so nothing here reaches out); it's kept like a picture
//! uploaded in the app (`actions::images::upload`), and the assistant puts
//! the `![](…)` it gets back into the page, description, card or slide
//! with the tools that edit those.

use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use super::{Ctx, Tool, ToolResult, board_id, number_schema, object, refused, uuid};
use crate::{actions, db::spaces::Holder};
use models::post::POST_IMAGE_MAX_BYTES;

pub(super) const TOOLS: &[Tool] = &[Tool {
    name: "upload_image",
    run: handler!(upload_image),
    title: "Upload a picture",
    description: "Uploads a picture (JPEG, PNG, WebP or GIF, base64) for a page (also wiki pages and study notes), a work item's description, a deck's cards or a presentation's slides: give exactly one of page_id, work_item, deck_id or presentation_id. \
It's redrawn (at most 1600 pixels a side, no metadata) and only the board's members can see it. Returns its address and Markdown (`![alt](/api/card-images/…)`) to put where it should show: \
update_page (mode \"append\" adds it at the end), update_work_item's description, a card's front or back, or a slide's text.",
    writes: true,
    destructive: false,
    schema: || {
        object(
            json!({
                "board_id": board_id(),
                "data": { "type": "string", "description": "The file's bytes as standard base64, or a data: URL (data:image/png;base64,…)." },
                "alt": { "type": "string", "maxLength": 300, "description": "What the picture shows, for the Markdown's alt text." },
                "page_id": uuid("The page it's for."),
                "work_item": number_schema(),
                "deck_id": uuid("The deck whose cards it's for."),
                "presentation_id": uuid("The presentation whose slides it's for."),
            }),
            &["board_id", "data"],
        )
    },
}];

#[derive(Deserialize)]
struct UploadImage {
    board_id: Uuid,
    data: String,
    #[serde(default)]
    alt: String,
    page_id: Option<Uuid>,
    work_item: Option<i32>,
    deck_id: Option<Uuid>,
    presentation_id: Option<Uuid>,
}

async fn upload_image(ctx: &Ctx<'_>, args: UploadImage) -> ToolResult {
    let targets = [
        args.page_id.map(Holder::Page),
        args.work_item.map(Holder::WorkItem),
        args.deck_id.map(Holder::Deck),
        args.presentation_id.map(Holder::Presentation),
    ];
    let mut given = targets.into_iter().flatten();
    let (Some(thing), None) = (given.next(), given.next()) else {
        return refused("give exactly one of page_id, work_item, deck_id or presentation_id: what the picture is for");
    };
    let upload = match decode(&args.data, POST_IMAGE_MAX_BYTES) {
        Ok(upload) => upload,
        Err(why) => return refused(why),
    };
    let url = actions::images::upload(&ctx.actor, args.board_id, thing, upload).await?;
    let alt = alt_text(&args.alt);
    Ok(json!({
        "url": url,
        "markdown": format!("![{alt}]({url})"),
        "absolute_url": ctx.url(url.clone()),
    }))
}

/// The bytes in `data`: base64 (standard, padding optional, whitespace
/// ignored), alone or in a `data:…;base64,` URL. Refused past `max` bytes
/// before decoding.
pub(super) fn decode(data: &str, max: usize) -> Result<Vec<u8>, String> {
    let not_base64 = || "data isn't base64 (or a base64 data: URL)".to_owned();
    let data = data.trim();
    let data = match data.strip_prefix("data:") {
        Some(url) => url.split_once(";base64,").ok_or_else(not_base64)?.1,
        None => data,
    };
    let clean: String = data.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    if clean.len() / 4 * 3 > max + 3 {
        return Err(format!("that can be up to {} MB", max / (1024 * 1024)));
    }
    let padded = match clean.len() % 4 {
        2 => format!("{clean}=="),
        3 => format!("{clean}="),
        _ => clean,
    };
    STANDARD.decode(padded).map_err(|_| not_base64())
}

/// Alt text that can't end the Markdown's brackets early.
fn alt_text(alt: &str) -> String {
    let alt: String = alt.chars().filter(|c| !matches!(c, '[' | ']')).map(|c| if c.is_control() { ' ' } else { c }).collect();
    alt.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_base64_and_data_urls() {
        assert_eq!(decode("aGk=", POST_IMAGE_MAX_BYTES), Ok(b"hi".to_vec()));
        assert_eq!(decode("aGk", POST_IMAGE_MAX_BYTES), Ok(b"hi".to_vec()));
        assert_eq!(decode(" aG\nk= ", POST_IMAGE_MAX_BYTES), Ok(b"hi".to_vec()));
        assert_eq!(decode("data:image/png;base64,aGk=", POST_IMAGE_MAX_BYTES), Ok(b"hi".to_vec()));
        assert!(decode("data:image/png,hi", POST_IMAGE_MAX_BYTES).is_err());
        assert!(decode("not base64!", POST_IMAGE_MAX_BYTES).is_err());
    }

    #[test]
    fn huge_data_is_over_the_limit_without_decoding() {
        let huge = "A".repeat(POST_IMAGE_MAX_BYTES / 3 * 4 + 400);
        assert!(decode(&huge, POST_IMAGE_MAX_BYTES).unwrap_err().contains("MB"));
    }

    #[test]
    fn alt_text_stays_inside_its_brackets() {
        assert_eq!(alt_text(" A [chart]\nof x "), "A chart of x");
    }
}
