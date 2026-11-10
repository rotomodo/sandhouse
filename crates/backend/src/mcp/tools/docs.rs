//! Diagrams and presentations: renaming, copying, the trash. (Decks and
//! quizzes are files: `files.rs`.) Each calls the same action as the app
//! (`actions::diagrams`, `actions::slides`). Deleting for good stays in the
//! app.

use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    Ctx, Tool, ToolResult, board_id,
    diagrams::{DiagramArgs, get_diagram},
    object,
    slides::{PresentationArgs, get_presentation},
    uuid,
};
use crate::actions;
use models::{diagram::MAX_TITLE as MAX_DIAGRAM_TITLE, slides::MAX_TITLE as MAX_PRESENTATION_TITLE};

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
