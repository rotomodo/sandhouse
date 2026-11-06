//! Slide spaces: listing, reading, making and rewriting presentations, each
//! slide a layout filled in with Markdown. Renaming, copying and the trash
//! are in `docs.rs`.

use std::collections::HashSet;

use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    Ctx, Tool, ToolError, ToolResult, board_id, enum_schema, live_space, object, one_of, refused, space_id, spaces_of,
    uuid,
};
use crate::{
    actions::{self, Need},
    db::{self, spaces::Holder},
};
use models::{
    board::Permission,
    slides::{
        MAX_SLIDE_TITLE, MAX_SLIDES, MAX_TEXT, MAX_TITLE, Saved, Slide, SlideDoc, SlideLayout, SlideTheme,
        validate_title,
    },
    space::SpaceKind,
};

pub(super) const TOOLS: &[Tool] = &[
    Tool {
        name: "list_presentations",
        run: handler!(list_presentations),
        title: "List presentations",
        description: "The presentations on a board, or in one slide space: id, title, theme and how many slides each has.",
        writes: false,
        destructive: false,
        schema: || {
            object(
                json!({ "board_id": board_id(), "space_id": space_id("Only presentations in this slide space.") }),
                &["board_id"],
            )
        },
    },
    Tool {
        name: "get_presentation",
        run: handler!(get_presentation),
        title: "Read a presentation",
        description: "A presentation's theme and slides (layout, title, Markdown, speaker notes), in the same form update_presentation takes, and its version.",
        writes: false,
        destructive: false,
        schema: || {
            object(
                json!({ "board_id": board_id(), "presentation_id": uuid("The presentation's id.") }),
                &["board_id", "presentation_id"],
            )
        },
    },
    Tool {
        name: "create_presentation",
        run: handler!(create_presentation),
        title: "Make a new presentation",
        description: PRESENTATION_GUIDE,
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "space_id": space_id("The slide space to add it to (make one with create_space, kind \"slides\")."),
                    "title": { "type": "string", "maxLength": MAX_TITLE },
                    "theme": enum_schema::<SlideTheme>(),
                    "slides": slides_schema(),
                }),
                &["board_id", "space_id", "title", "slides"],
            )
        },
    },
    Tool {
        name: "update_presentation",
        run: handler!(update_presentation),
        title: "Rewrite a presentation",
        description: "Replaces a presentation's slides with those given (read it with get_presentation first and send it back changed; same form as create_presentation). \
Keep each slide's id to keep it the same slide (people following a live presentation stay on it); a slide without one is new. \
With `version` from get_presentation, it's refused if someone has saved since, so you don't undo their changes: read it again and retry.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "presentation_id": uuid("The presentation's id."),
                    "version": { "type": "integer", "description": "The version get_presentation gave; leave out to save over whatever's there." },
                    "title": { "type": "string", "maxLength": MAX_TITLE, "description": "A new title, if it needs one." },
                    "theme": enum_schema::<SlideTheme>(),
                    "slides": slides_schema(),
                }),
                &["board_id", "presentation_id", "slides"],
            )
        },
    },
];

fn slides_schema() -> Value {
    json!({
        "type": "array",
        "maxItems": MAX_SLIDES,
        "items": object(
            json!({
                "id": uuid("Keep a slide's id from get_presentation to keep it the same slide; leave out for a new one."),
                "layout": enum_schema::<SlideLayout>(),
                "title": { "type": "string", "maxLength": MAX_SLIDE_TITLE, "description": "Plain text: the heading, or a picture's caption." },
                "body": { "type": "string", "maxLength": MAX_TEXT, "description": "Markdown: the subtitle, the content, the left column or the picture." },
                "aside": { "type": "string", "maxLength": MAX_TEXT, "description": "Markdown: the right column (columns layout only)." },
                "notes": { "type": "string", "maxLength": MAX_TEXT, "description": "The speaker's notes, Markdown." },
            }),
            &[],
        ),
    })
}

const PRESENTATION_GUIDE: &str = "Adds a presentation to a slide space: slides, each a layout filled in with Markdown, which the board can present and follow along. \
Slides: {layout, title, body, aside, notes}. layout is title (a big title, with a subtitle in body), content (the default: title over Markdown in body: \
lists, code, equations, pictures as ![](https://...)), columns (title over two columns: body on the left, aside on the right), section (a big heading \
between parts, optional subtitle in body) or picture (body is the picture, title its caption). notes are the speaker's notes, shown only in the presenter view. \
Keep a slide to a heading and three to six short points; split more over several slides, and start with a title slide. \
theme is paper (the default: dark on white), night, sand, ocean or mint.";

#[derive(Deserialize)]
struct SlideIn {
    id: Option<Uuid>,
    #[serde(default)]
    layout: Option<String>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    aside: String,
    #[serde(default)]
    notes: String,
}

/// The slides an assistant sent, as a presentation: layouts and the theme
/// read from their slugs, ids kept where given (and not repeated) and made
/// where not.
fn slide_doc(theme: Option<String>, slides: Vec<SlideIn>) -> Result<SlideDoc, ToolError> {
    let theme = match theme.as_deref() {
        None | Some("") => SlideTheme::default(),
        Some(slug) => match SlideTheme::from_slug(slug) {
            Some(theme) => theme,
            None => return refused(one_of::<SlideTheme>("theme")),
        },
    };
    let mut seen = HashSet::new();
    let mut doc = SlideDoc { theme, slides: Vec::with_capacity(slides.len()) };
    for (i, slide) in slides.into_iter().enumerate() {
        let layout = match slide.layout.as_deref() {
            None | Some("") => SlideLayout::default(),
            Some(slug) => match SlideLayout::from_slug(slug) {
                Some(layout) => layout,
                None => return refused(format!("slide {}: {}", i + 1, one_of::<SlideLayout>("layout"))),
            },
        };
        let id = slide.id.filter(|id| seen.insert(*id)).unwrap_or_else(Uuid::new_v4);
        seen.insert(id);
        doc.slides.push(Slide {
            id,
            layout,
            title: slide.title.trim().to_owned(),
            body: slide.body,
            aside: slide.aside,
            notes: slide.notes,
        });
    }
    doc.validate().map_err(ToolError::Refused)?;
    Ok(doc)
}

#[derive(Deserialize)]
struct ListPresentations {
    board_id: Uuid,
    space_id: Option<Uuid>,
}

async fn list_presentations(ctx: &Ctx<'_>, args: ListPresentations) -> ToolResult {
    ctx.board(args.board_id, Need::Read).await?;
    let db = &ctx.state.db;
    let spaces = spaces_of(ctx, args.board_id, args.space_id, SpaceKind::Slides).await?;
    let mut presentations = Vec::new();
    for space in spaces {
        for presentation in db::presentations::list(db, args.board_id, space).await? {
            presentations.push(json!({
                "id": presentation.id,
                "space_id": presentation.space_id,
                "title": presentation.title,
                "theme": presentation.theme.slug(),
                "slides": presentation.slide_count,
                "updated_at": presentation.updated_at,
            }));
        }
    }
    Ok(json!({ "presentations": presentations }))
}

#[derive(Deserialize)]
pub(super) struct PresentationArgs {
    pub(super) board_id: Uuid,
    pub(super) presentation_id: Uuid,
}

pub(super) async fn get_presentation(ctx: &Ctx<'_>, args: PresentationArgs) -> ToolResult {
    ctx.within(args.board_id, Holder::Presentation(args.presentation_id), Need::Read).await?;
    let Some(presentation) = db::presentations::find(&ctx.state.db, args.board_id, args.presentation_id).await? else {
        return refused("no such presentation on this board");
    };
    let slides: Vec<Value> = presentation
        .doc
        .slides
        .iter()
        .map(|slide| {
            json!({
                "id": slide.id,
                "layout": slide.layout.slug(),
                "title": slide.title,
                "body": slide.body,
                "aside": slide.aside,
                "notes": slide.notes,
            })
        })
        .collect();
    Ok(json!({
        "id": presentation.id,
        "space_id": presentation.space_id,
        "title": presentation.title,
        "theme": presentation.doc.theme.slug(),
        "version": presentation.version,
        "in_trash": presentation.trashed_at.is_some(),
        "slides": slides,
    }))
}

#[derive(Deserialize)]
struct CreatePresentation {
    board_id: Uuid,
    space_id: Uuid,
    title: String,
    theme: Option<String>,
    slides: Vec<SlideIn>,
}

async fn create_presentation(ctx: &Ctx<'_>, args: CreatePresentation) -> ToolResult {
    ctx.within(args.board_id, Holder::Space(args.space_id), Need::Write(Permission::Edit)).await?;
    live_space(ctx, args.board_id, args.space_id, &[SpaceKind::Slides]).await?;
    validate_title(args.title.trim()).map_err(ToolError::Refused)?;
    let doc = slide_doc(args.theme, args.slides)?;
    let id = actions::slides::create(&ctx.actor, args.board_id, args.space_id, &args.title, &doc).await?;
    get_presentation(ctx, PresentationArgs { board_id: args.board_id, presentation_id: id }).await
}

#[derive(Deserialize)]
struct UpdatePresentation {
    board_id: Uuid,
    presentation_id: Uuid,
    version: Option<i32>,
    title: Option<String>,
    theme: Option<String>,
    slides: Vec<SlideIn>,
}

async fn update_presentation(ctx: &Ctx<'_>, args: UpdatePresentation) -> ToolResult {
    ctx.within(args.board_id, Holder::Presentation(args.presentation_id), Need::Write(Permission::Edit)).await?;
    let db = &ctx.state.db;
    let title = args.title.as_deref().map(str::trim).filter(|title| !title.is_empty());
    if let Some(title) = title {
        validate_title(title).map_err(ToolError::Refused)?;
    }
    let Some(current) = db::presentations::find(db, args.board_id, args.presentation_id).await? else {
        return refused("no such presentation on this board");
    };
    // Left out, the theme stays as it is.
    let theme = args.theme.or_else(|| Some(current.doc.theme.slug().to_owned()));
    let doc = slide_doc(theme, args.slides)?;
    let base = args.version.unwrap_or(current.version);
    if let Saved::Behind { latest } =
        actions::slides::save(&ctx.actor, args.board_id, args.presentation_id, base, &doc).await?
    {
        return refused(format!(
            "someone saved this presentation since version {base} (it's at version {} now); read it again with get_presentation and redo your change on that",
            latest.version
        ));
    }
    if let Some(title) = title {
        actions::slides::rename(&ctx.actor, args.board_id, args.presentation_id, title).await?;
    }
    get_presentation(ctx, PresentationArgs { board_id: args.board_id, presentation_id: args.presentation_id }).await
}
