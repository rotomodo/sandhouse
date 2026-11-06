//! Diagrams, presentations and study decks: renaming, copying, the trash.
//! Each calls the same action as the app (`actions::diagrams`,
//! `actions::slides`, `actions::study`). Deleting for good stays in the app.

use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    Ctx, Tool, ToolResult, board_id,
    diagrams::{DiagramArgs, get_diagram},
    object, refused,
    slides::{PresentationArgs, get_presentation},
    study::{DeckArgs, get_deck},
    uuid,
};
use crate::actions;
use models::{
    diagram::MAX_TITLE as MAX_DIAGRAM_TITLE,
    slides::MAX_TITLE as MAX_PRESENTATION_TITLE,
    study::{MAX_DECK_DESCRIPTION, MAX_DECK_TITLE},
};

pub(super) const TOOLS: &[Tool] = &[
    Tool {
        name: "rename_diagram",
        run: handler!(rename_diagram),
        title: "Rename a diagram",
        description: "Gives a diagram a new title, leaving its shapes and arrows as they are.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "diagram_id": uuid("The diagram's id."),
                    "title": { "type": "string", "minLength": 1, "maxLength": MAX_DIAGRAM_TITLE },
                }),
                &["board_id", "diagram_id", "title"],
            )
        },
    },
    Tool {
        name: "duplicate_diagram",
        run: handler!(duplicate_diagram),
        title: "Copy a diagram",
        description: "Copies a diagram into the same diagram space, after the others, and returns the copy (as get_diagram does).",
        writes: true,
        destructive: false,
        schema: diagram_schema,
    },
    Tool {
        name: "trash_diagram",
        run: handler!(trash_diagram),
        title: "Move a diagram to the trash",
        description: "Moves a diagram to the board's trash, where members can restore it (restore_diagram).",
        writes: true,
        destructive: true,
        schema: diagram_schema,
    },
    Tool {
        name: "restore_diagram",
        run: handler!(restore_diagram),
        title: "Restore a diagram from the trash",
        description: "Takes a diagram out of the board's trash, back into its diagram space.",
        writes: true,
        destructive: false,
        schema: diagram_schema,
    },
    Tool {
        name: "rename_presentation",
        run: handler!(rename_presentation),
        title: "Rename a presentation",
        description: "Gives a presentation a new title, leaving its slides as they are.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "presentation_id": uuid("The presentation's id."),
                    "title": { "type": "string", "minLength": 1, "maxLength": MAX_PRESENTATION_TITLE },
                }),
                &["board_id", "presentation_id", "title"],
            )
        },
    },
    Tool {
        name: "duplicate_presentation",
        run: handler!(duplicate_presentation),
        title: "Copy a presentation",
        description: "Copies a presentation into the same slide space, after the others, and returns the copy (as get_presentation does).",
        writes: true,
        destructive: false,
        schema: presentation_schema,
    },
    Tool {
        name: "trash_presentation",
        run: handler!(trash_presentation),
        title: "Move a presentation to the trash",
        description: "Moves a presentation to the board's trash, where members can restore it (restore_presentation). If it's being presented live, that ends.",
        writes: true,
        destructive: true,
        schema: presentation_schema,
    },
    Tool {
        name: "restore_presentation",
        run: handler!(restore_presentation),
        title: "Restore a presentation from the trash",
        description: "Takes a presentation out of the board's trash, back into its slide space.",
        writes: true,
        destructive: false,
        schema: presentation_schema,
    },
    Tool {
        name: "update_deck",
        run: handler!(update_deck),
        title: "Change a deck",
        description: "Changes a flash card deck's title or description (leave one out to keep it). Its cards change with add_cards, update_card and delete_card.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "deck_id": uuid("The deck's id."),
                    "title": { "type": "string", "minLength": 1, "maxLength": MAX_DECK_TITLE },
                    "description": { "type": "string", "maxLength": MAX_DECK_DESCRIPTION, "description": "\"\" for none." },
                }),
                &["board_id", "deck_id"],
            )
        },
    },
    Tool {
        name: "trash_deck",
        run: handler!(trash_deck),
        title: "Move a deck to the trash",
        description: "Moves a flash card deck, with its cards, to the board's trash, where members can restore it (restore_deck).",
        writes: true,
        destructive: true,
        schema: deck_schema,
    },
    Tool {
        name: "restore_deck",
        run: handler!(restore_deck),
        title: "Restore a deck from the trash",
        description: "Takes a flash card deck, with its cards, out of the board's trash, back into its study space.",
        writes: true,
        destructive: false,
        schema: deck_schema,
    },
];

fn diagram_schema() -> Value {
    object(json!({ "board_id": board_id(), "diagram_id": uuid("The diagram's id.") }), &["board_id", "diagram_id"])
}

fn presentation_schema() -> Value {
    object(
        json!({ "board_id": board_id(), "presentation_id": uuid("The presentation's id.") }),
        &["board_id", "presentation_id"],
    )
}

fn deck_schema() -> Value {
    object(json!({ "board_id": board_id(), "deck_id": uuid("The deck's id.") }), &["board_id", "deck_id"])
}

// --- Diagrams -------------------------------------------------------------------

#[derive(Deserialize)]
struct RenameDiagram {
    board_id: Uuid,
    diagram_id: Uuid,
    title: String,
}

async fn rename_diagram(ctx: &Ctx<'_>, args: RenameDiagram) -> ToolResult {
    actions::diagrams::rename(&ctx.actor, args.board_id, args.diagram_id, &args.title).await?;
    Ok(json!({
        "id": args.diagram_id,
        "title": args.title.trim(),
        "url": ctx.url(format!("/boards/{}/diagrams/{}", args.board_id, args.diagram_id)),
    }))
}

async fn duplicate_diagram(ctx: &Ctx<'_>, args: DiagramArgs) -> ToolResult {
    let copy = actions::diagrams::duplicate(&ctx.actor, args.board_id, args.diagram_id).await?;
    get_diagram(ctx, DiagramArgs { board_id: args.board_id, diagram_id: copy }).await
}

async fn trash_diagram(ctx: &Ctx<'_>, args: DiagramArgs) -> ToolResult {
    actions::diagrams::trash(&ctx.actor, args.board_id, args.diagram_id).await?;
    Ok(json!({ "trashed": args.diagram_id }))
}

async fn restore_diagram(ctx: &Ctx<'_>, args: DiagramArgs) -> ToolResult {
    actions::diagrams::restore(&ctx.actor, args.board_id, args.diagram_id).await?;
    Ok(json!({
        "restored": args.diagram_id,
        "url": ctx.url(format!("/boards/{}/diagrams/{}", args.board_id, args.diagram_id)),
    }))
}

// --- Presentations ----------------------------------------------------------------

#[derive(Deserialize)]
struct RenamePresentation {
    board_id: Uuid,
    presentation_id: Uuid,
    title: String,
}

async fn rename_presentation(ctx: &Ctx<'_>, args: RenamePresentation) -> ToolResult {
    actions::slides::rename(&ctx.actor, args.board_id, args.presentation_id, &args.title).await?;
    Ok(json!({
        "id": args.presentation_id,
        "title": args.title.trim(),
        "url": presentation_url(ctx, args.board_id, args.presentation_id),
    }))
}

async fn duplicate_presentation(ctx: &Ctx<'_>, args: PresentationArgs) -> ToolResult {
    let copy = actions::slides::duplicate(&ctx.actor, args.board_id, args.presentation_id).await?;
    let mut answer = get_presentation(ctx, PresentationArgs { board_id: args.board_id, presentation_id: copy }).await?;
    answer["url"] = presentation_url(ctx, args.board_id, copy).into();
    Ok(answer)
}

async fn trash_presentation(ctx: &Ctx<'_>, args: PresentationArgs) -> ToolResult {
    actions::slides::trash(&ctx.actor, args.board_id, args.presentation_id).await?;
    Ok(json!({ "trashed": args.presentation_id }))
}

async fn restore_presentation(ctx: &Ctx<'_>, args: PresentationArgs) -> ToolResult {
    actions::slides::restore(&ctx.actor, args.board_id, args.presentation_id).await?;
    Ok(json!({
        "restored": args.presentation_id,
        "url": presentation_url(ctx, args.board_id, args.presentation_id),
    }))
}

fn presentation_url(ctx: &Ctx<'_>, board: Uuid, presentation: Uuid) -> String {
    ctx.url(format!("/boards/{board}/presentations/{presentation}"))
}

// --- Decks ------------------------------------------------------------------------

#[derive(Deserialize)]
struct UpdateDeck {
    board_id: Uuid,
    deck_id: Uuid,
    title: Option<String>,
    description: Option<String>,
}

/// Either left out keeps what's there.
async fn update_deck(ctx: &Ctx<'_>, args: UpdateDeck) -> ToolResult {
    if args.title.is_none() && args.description.is_none() {
        return refused("give a new title, a description, or both");
    }
    // The deck as it is, for what's left out (this checks it may be read;
    // the action checks it may be changed).
    let current = get_deck(ctx, DeckArgs { board_id: args.board_id, deck_id: args.deck_id }).await?;
    if current["in_trash"] == true {
        return refused("that deck is in the trash; restore it first (restore_deck)");
    }
    let kept = |field: &str| current[field].as_str().unwrap_or_default().to_owned();
    let title = args.title.unwrap_or_else(|| kept("title"));
    let description = args.description.unwrap_or_else(|| kept("description"));
    actions::study::update_deck(&ctx.actor, args.board_id, args.deck_id, &title, &description).await?;
    get_deck(ctx, DeckArgs { board_id: args.board_id, deck_id: args.deck_id }).await
}

async fn trash_deck(ctx: &Ctx<'_>, args: DeckArgs) -> ToolResult {
    actions::study::trash_deck(&ctx.actor, args.board_id, args.deck_id).await?;
    Ok(json!({ "trashed": args.deck_id }))
}

async fn restore_deck(ctx: &Ctx<'_>, args: DeckArgs) -> ToolResult {
    actions::study::restore_deck(&ctx.actor, args.board_id, args.deck_id).await?;
    Ok(json!({
        "restored": args.deck_id,
        "url": ctx.url(format!("/boards/{}/decks/{}", args.board_id, args.deck_id)),
    }))
}
