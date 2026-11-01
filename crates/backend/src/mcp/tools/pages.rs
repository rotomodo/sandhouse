//! Pages beyond writing them: copying, moving, the trash and their history.
//! The changes go through the app's own actions (`actions::pages`); the
//! reads check access and answer in a shape made for assistants.

use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{BoardArgs, Ctx, PageArgs, Tool, ToolResult, board_id, object, page_json, refused, uuid};
use crate::{
    actions::{self, Need},
    db::{self, spaces::Holder},
};
use models::{page::DiffKind, space::Visibility, user::PublicUser};

/// At most this many revisions in `page_history`, newest first.
const MAX_REVISIONS: usize = 200;

pub(super) const TOOLS: &[Tool] = &[
    Tool {
        name: "set_page_visibility",
        run: handler!(set_page_visibility),
        title: "Change who sees a page",
        description: "Limits who sees a page, and every page under it, to fewer than see what it's in (its space and the pages above it), or takes its limit away. \
`limit` is `private` (only you; only whoever added the page can), `members` (the board members named in `members`, by username, and you; within a members-only space or page, only people already on that list), \
`board` (everyone on the board but not the public: only in a public wiki), or `none` to see it as what it's in does. Only levels below what's above it are allowed (nothing, under a page or space only one person sees). \
Takes edit access, and having added the page or the Manage spaces permission (Publish spaces will do for `board` and back). read_page's `limit` shows the current one.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "page_id": uuid("The page."),
                    "limit": { "type": "string", "enum": ["none", "private", "members", "board"] },
                    "members": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "For `members`: the usernames of the board members who may see it (you're always among them).",
                    },
                }),
                &["board_id", "page_id", "limit"],
            )
        },
    },
    Tool {
        name: "duplicate_page",
        run: handler!(duplicate_page),
        title: "Copy a page",
        description: "Copies a page, with every page under it, right after it in its space. The copy's title says it's a copy; returns the copy.",
        writes: true,
        destructive: false,
        schema: || {
            object(json!({ "board_id": board_id(), "page_id": uuid("The page to copy.") }), &["board_id", "page_id"])
        },
    },
    Tool {
        name: "move_page",
        run: handler!(move_page),
        title: "Move a page",
        description: "Moves a page, with the pages under it, within its space: under parent_id, or to the top level if parent_id is left out; just before the page before_id there, or last if before_id is left out. \
To reorder a page among its siblings, give its current parent_id (from list_pages). A page can't go under itself or a page under it, or into another space.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "page_id": uuid("The page to move."),
                    "parent_id": uuid("The page to put it under, in the same space; leave out for the top level."),
                    "before_id": uuid("A page with that parent to put it just before; leave out to put it last."),
                }),
                &["board_id", "page_id"],
            )
        },
    },
    Tool {
        name: "restore_page",
        run: handler!(restore_page),
        title: "Restore a page from the trash",
        description: "Takes a page out of the board's trash (see list_trash), with the pages that went in with it. If the page it was under is still in the trash, it comes back at the top level.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({ "board_id": board_id(), "page_id": uuid("The trashed page's id.") }),
                &["board_id", "page_id"],
            )
        },
    },
    Tool {
        name: "list_trash",
        run: handler!(list_trash),
        title: "List the trash",
        description: "Everything in a board's trash that you can see: pages, work items, study decks, diagrams, presentations and whole spaces, most recently trashed first. \
Each says its kind, id (a number for work items), title, when and by whom it was trashed, and `restore_with`: the tool that puts it back.",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id() }), &["board_id"]),
    },
    Tool {
        name: "page_history",
        run: handler!(page_history),
        title: "A page's history",
        description: "A page's revisions, newest first; the first is the page as it is now. Each has a revision_id for read_revision and restore_revision, its title, who edited it and when.",
        writes: false,
        destructive: false,
        schema: || {
            object(json!({ "board_id": board_id(), "page_id": uuid("The page's id.") }), &["board_id", "page_id"])
        },
    },
    Tool {
        name: "read_revision",
        run: handler!(read_revision),
        title: "Read a revision",
        description: "One revision of a page in full (title and Markdown body), with what it changed from the revision before: lines removed (\"- \") and added (\"+ \"), and the old title if it changed.",
        writes: false,
        destructive: false,
        schema: || object(revision_fields(), &["board_id", "page_id", "revision_id"]),
    },
    Tool {
        name: "restore_revision",
        run: handler!(restore_revision),
        title: "Put a page back to a revision",
        description: "Sets a page's title and body back to what a revision (from page_history) said. It's saved as a new revision, so the history after it is kept and this can be undone the same way. \
It replaces what the page says now, including anyone's later edits.",
        writes: true,
        destructive: true,
        schema: || object(revision_fields(), &["board_id", "page_id", "revision_id"]),
    },
];

fn revision_fields() -> Value {
    json!({
        "board_id": board_id(),
        "page_id": uuid("The page's id."),
        "revision_id": uuid("A revision's id, from page_history."),
    })
}

/// The page as it is now, for answers after a change.
async fn page_now(ctx: &Ctx<'_>, board: Uuid, page: Uuid) -> ToolResult {
    match db::pages::find(&ctx.state.db, board, page).await? {
        Some(page) => Ok(page_json(ctx, &page)),
        None => refused("no such page on this board"),
    }
}

async fn duplicate_page(ctx: &Ctx<'_>, args: PageArgs) -> ToolResult {
    let copy = actions::pages::duplicate(&ctx.actor, args.board_id, args.page_id).await?;
    page_now(ctx, args.board_id, copy).await
}

#[derive(Deserialize)]
struct MovePage {
    board_id: Uuid,
    page_id: Uuid,
    parent_id: Option<Uuid>,
    before_id: Option<Uuid>,
}

async fn move_page(ctx: &Ctx<'_>, args: MovePage) -> ToolResult {
    actions::pages::place(&ctx.actor, args.board_id, args.page_id, args.parent_id, args.before_id).await?;
    page_now(ctx, args.board_id, args.page_id).await
}

async fn restore_page(ctx: &Ctx<'_>, args: PageArgs) -> ToolResult {
    actions::pages::restore(&ctx.actor, args.board_id, args.page_id).await?;
    page_now(ctx, args.board_id, args.page_id).await
}

/// Who trashed something, by username.
fn by(user: &Option<PublicUser>) -> Option<String> {
    user.as_ref().and_then(|user| user.username.clone())
}

async fn list_trash(ctx: &Ctx<'_>, args: BoardArgs) -> ToolResult {
    let board = args.board_id;
    ctx.board(board, Need::Read).await?;
    let db = &ctx.state.db;
    let user = ctx.user();

    // (when, entry), sorted newest first below.
    let mut trash = Vec::new();
    for page in db::pages::trashed(db, board, user).await? {
        trash.push((
            page.trashed_at,
            json!({
                "kind": "page",
                "id": page.id,
                "space_id": page.space_id,
                "title": page.display_title(),
                "pages_inside": page.inside,
                "trashed_at": page.trashed_at,
                "trashed_by": by(&page.trashed_by),
                "restore_with": "restore_page",
            }),
        ));
    }
    for item in db::work_items::trashed(db, board, user).await? {
        trash.push((
            item.trashed_at,
            json!({
                "kind": "work_item",
                "number": item.number,
                "space_id": item.space_id,
                "title": item.title,
                "state": item.state.slug(),
                "trashed_at": item.trashed_at,
                "trashed_by": by(&item.trashed_by),
                "restore_with": "restore_work_item",
            }),
        ));
    }
    for deck in db::study::trashed_decks(db, board, user).await? {
        trash.push((
            deck.trashed_at,
            json!({
                "kind": "deck",
                "id": deck.id,
                "space_id": deck.space_id,
                "title": deck.title,
                "cards": deck.cards,
                "trashed_at": deck.trashed_at,
                "trashed_by": by(&deck.trashed_by),
                "restore_with": "restore_deck",
            }),
        ));
    }
    for diagram in db::diagrams::trashed(db, board, user).await? {
        trash.push((
            diagram.trashed_at,
            json!({
                "kind": "diagram",
                "id": diagram.id,
                "space_id": diagram.space_id,
                "space_title": diagram.space_title,
                "title": diagram.title,
                "trashed_at": diagram.trashed_at,
                "trashed_by": by(&diagram.trashed_by),
                "restore_with": "restore_diagram",
            }),
        ));
    }
    for presentation in db::presentations::trashed(db, board, user).await? {
        trash.push((
            presentation.trashed_at,
            json!({
                "kind": "presentation",
                "id": presentation.id,
                "space_id": presentation.space_id,
                "space_title": presentation.space_title,
                "title": presentation.title,
                "trashed_at": presentation.trashed_at,
                "trashed_by": by(&presentation.trashed_by),
                "restore_with": "restore_presentation",
            }),
        ));
    }
    for space in db::spaces::trashed(db, board, user).await? {
        trash.push((
            space.trashed_at,
            json!({
                "kind": "space",
                "id": space.id,
                "space_kind": space.kind.slug(),
                "title": space.title,
                "private": space.private,
                "trashed_at": space.trashed_at,
                "trashed_by": by(&space.trashed_by),
                "restore_with": "restore_space",
            }),
        ));
    }
    trash.sort_by(|a, b| b.0.cmp(&a.0));
    let trash: Vec<Value> = trash.into_iter().map(|(_, entry)| entry).collect();
    Ok(json!({ "trash": trash, "url": ctx.url(format!("/boards/{board}/trash")) }))
}

async fn page_history(ctx: &Ctx<'_>, args: PageArgs) -> ToolResult {
    ctx.within(args.board_id, Holder::Page(args.page_id), Need::Read).await?;
    let Some(revisions) = db::pages::history(&ctx.state.db, args.board_id, args.page_id).await? else {
        return refused("no such page on this board");
    };
    let total = revisions.len();
    let revisions: Vec<Value> = revisions
        .iter()
        .take(MAX_REVISIONS)
        .enumerate()
        .map(|(i, revision)| {
            json!({
                "revision_id": revision.id,
                "title": revision.display_title(),
                "edited_by": by(&revision.edited_by),
                "started_at": revision.created_at,
                "last_saved_at": revision.updated_at,
                "current": i == 0,
            })
        })
        .collect();
    Ok(json!({
        "page_id": args.page_id,
        "revisions": revisions,
        "total": total,
        "url": ctx.url(format!("/boards/{}/pages/{}", args.board_id, args.page_id)),
    }))
}

#[derive(Deserialize)]
struct RevisionArgs {
    board_id: Uuid,
    page_id: Uuid,
    revision_id: Uuid,
}

async fn read_revision(ctx: &Ctx<'_>, args: RevisionArgs) -> ToolResult {
    ctx.within(args.board_id, Holder::Page(args.page_id), Need::Read).await?;
    let Some(view) = db::pages::revision(&ctx.state.db, args.board_id, args.page_id, args.revision_id).await? else {
        return refused("no such revision of that page; see page_history");
    };
    // Only what changed: the lines kept would repeat the body.
    let changes: Vec<String> = view
        .diff
        .iter()
        .filter_map(|line| match line.kind {
            DiffKind::Same => None,
            DiffKind::Added => Some(format!("+ {}", line.text)),
            DiffKind::Removed => Some(format!("- {}", line.text)),
        })
        .collect();
    Ok(json!({
        "page_id": args.page_id,
        "revision_id": view.revision.id,
        "title": view.revision.title,
        "old_title": view.old_title,
        "body": view.body,
        "changes": changes,
        "edited_by": by(&view.revision.edited_by),
        "started_at": view.revision.created_at,
        "last_saved_at": view.revision.updated_at,
    }))
}

async fn restore_revision(ctx: &Ctx<'_>, args: RevisionArgs) -> ToolResult {
    actions::pages::restore_revision(&ctx.actor, args.board_id, args.page_id, args.revision_id).await?;
    page_now(ctx, args.board_id, args.page_id).await
}

#[derive(Deserialize)]
struct SetPageVisibility {
    board_id: Uuid,
    page_id: Uuid,
    limit: String,
    #[serde(default)]
    members: Vec<String>,
}

async fn set_page_visibility(ctx: &Ctx<'_>, args: SetPageVisibility) -> ToolResult {
    let to = match args.limit.as_str() {
        "none" => None,
        "private" => Some(Visibility::Private),
        "board" => Some(Visibility::Board),
        "members" => {
            if args.members.len() > Visibility::MAX_MEMBERS {
                return refused(format!("at most {} members", Visibility::MAX_MEMBERS));
            }
            let on_board = db::boards::settings(&ctx.state.db, args.board_id)
                .await?
                .map(|settings| settings.members)
                .unwrap_or_default();
            let mut members = Vec::new();
            for name in &args.members {
                let name = name.trim().trim_start_matches('@');
                match on_board.iter().find(|member| member.user.username.as_deref().is_some_and(|it| it.eq_ignore_ascii_case(name))) {
                    Some(member) => members.push(member.user.id),
                    None => return refused(format!("{name} isn't a member of this board")),
                }
            }
            Some(Visibility::Members(members))
        }
        _ => return refused("`limit` is one of none, private, members or board"),
    };
    actions::pages::set_visibility(&ctx.actor, args.board_id, args.page_id, to).await?;
    page_now(ctx, args.board_id, args.page_id).await
}
