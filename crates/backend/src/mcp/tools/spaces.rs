//! Boards and spaces: the boards a token reaches, a board's spaces and
//! members, searching it, and adding, renaming, reordering, sharing and
//! trashing spaces; and the board's trash, of every kind.

use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    BoardArgs, Ctx, Tool, ToolResult, board_id, by, enum_schema, live_space, members_named, object, one_of, refused,
    space_id,
};
use crate::{
    actions::{self, Need},
    db::{self, spaces::Holder},
};
use models::{
    board::Permission,
    space::{Space, SpaceKind, Visibility},
    token::TokenAccess,
};

pub(super) const TOOLS: &[Tool] = &[
    Tool {
        name: "list_boards",
        run: handler!(list_boards, no_args),
        title: "List boards",
        description: "The boards this token can reach, with your role on each, whether MCP is on there, and what you may do through it (and if not, why).",
        writes: false,
        destructive: false,
        schema: || object(json!({}), &[]),
    },
    Tool {
        name: "get_board",
        run: handler!(get_board),
        title: "Get a board",
        description: "A board's name, description, your role and permissions, its spaces (pages, todo boards, wikis, study, diagrams, slides, custom apps, LaTeX) with their ids, and its members.",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id() }), &["board_id"]),
    },
    Tool {
        name: "search",
        run: handler!(search),
        title: "Search a board",
        description: "Finds pages (in pages spaces, wikis and study notes) and work items whose title or text contains the words given, ignoring case.",
        writes: false,
        destructive: false,
        schema: || {
            object(
                json!({ "board_id": board_id(), "query": { "type": "string", "minLength": 1, "description": "Text to look for." } }),
                &["board_id", "query"],
            )
        },
    },
    Tool {
        name: "create_space",
        run: handler!(create_space),
        title: "Add a space",
        description: "Adds a project space to a board: \"pages\" (nested notes), \"todo\" (a todo board of work items), \"wiki\" (documentation with a Home page), \"study\" (flash cards and notes), \"diagram\" (boxes and arrows), \"slides\" (presentations), \"app\" (a custom app; write it with set_app) or \"latex\" (LaTeX documents compiled to PDF, with a shared library of references). A private one is only seen by you.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "kind": enum_schema::<SpaceKind>(),
                    "title": { "type": "string", "maxLength": Space::MAX_TITLE },
                    "emoji": { "type": "string", "description": "One emoji shown in place of the kind's icon." },
                    "private": { "type": "boolean", "description": "Only you see it; any member can add one. Default false (shared with the board)." },
                }),
                &["board_id", "kind"],
            )
        },
    },
    Tool {
        name: "update_space",
        run: handler!(update_space),
        title: "Rename a space",
        description: "Changes a space's title, its emoji (\"\" for the kind's own icon), or both. What's left out stays as it is.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "space_id": space_id("The space."),
                    "title": { "type": "string", "minLength": 1, "maxLength": Space::MAX_TITLE },
                    "emoji": { "type": "string", "description": "One emoji, or \"\" for the kind's icon." },
                }),
                &["board_id", "space_id"],
            )
        },
    },
    Tool {
        name: "set_space_visibility",
        run: handler!(set_space_visibility),
        title: "Change who sees a space",
        description: "Changes who sees a space: `private` (only whoever added it; only they can make it so), `members` (only the board members named in `members`, by username, and you), `board` (everyone on the board) or `public` (anyone with the link: wiki, diagram, slides and study spaces only). \
Choosing members takes the Manage spaces permission unless you added the space; the whole board takes Manage spaces; public, and leaving public, take Publish spaces. \
Links to what's in it from texts that can then no longer see it say \"no longer visible\" to their readers.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "space_id": space_id("The space's id."),
                    "visibility": { "type": "string", "enum": ["private", "members", "board", "public"] },
                    "members": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "For `members`: the usernames of the board members who may see it (you're always among them).",
                    },
                }),
                &["board_id", "space_id", "visibility"],
            )
        },
    },
    Tool {
        name: "move_space",
        run: handler!(move_space),
        title: "Reorder a space",
        description: "Moves a space in the board's list of spaces: just before another space, or last if `before` is left out.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "space_id": space_id("The space to move."),
                    "before": space_id("The space to put it just before; left out, it goes last."),
                }),
                &["board_id", "space_id"],
            )
        },
    },
    Tool {
        name: "trash_space",
        run: handler!(trash_space),
        title: "Move a space to the trash",
        description: "Moves a space, with everything in it (pages, work items, decks, diagrams, presentations, its app), to the board's trash, where members can restore it.",
        writes: true,
        destructive: true,
        schema: || {
            object(json!({ "board_id": board_id(), "space_id": space_id("The space.") }), &["board_id", "space_id"])
        },
    },
    Tool {
        name: "restore_space",
        run: handler!(restore_space),
        title: "Restore a space from the trash",
        description: "Takes a space, with what went into the trash with it, out of the board's trash.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({ "board_id": board_id(), "space_id": space_id("The space, in the trash.") }),
                &["board_id", "space_id"],
            )
        },
    },
    Tool {
        name: "list_trash",
        run: handler!(list_trash),
        title: "List the trash",
        description: "Everything in a board's trash that you can see: pages, work items, study decks and quizzes, diagrams, presentations, LaTeX documents, folders and whole spaces, most recently trashed first. \
Each says its kind, id (a number for work items), title, when and by whom it was trashed, and `restore_with`: the tool that puts it back.",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id() }), &["board_id"]),
    },
];

async fn list_boards(ctx: &Ctx<'_>) -> ToolResult {
    let db = &ctx.state.db;
    let mine = db::boards::mine(db, ctx.user()).await?;
    let mut boards = Vec::new();
    for board in mine.boards.iter().filter(|board| ctx.bearer.allows_board(board.id)) {
        let Some(access) = db::boards::member_access(db, board.id, ctx.user()).await? else {
            continue;
        };
        let enabled = db::boards::mcp_enabled(db, board.id).await?.unwrap_or(false);
        let can_read = enabled && access.can(Permission::McpRead);
        // The same checks `Actor::allow` makes on each write, so this never
        // promises a change the write then refuses.
        let can_write = can_read
            && access.can(Permission::McpWrite)
            && ctx.bearer.access == TokenAccess::Write
            && ctx.bearer.verified;
        // Why not, since each needs a different fix.
        let cant_write_because = if !enabled {
            Some("MCP is off for this board (its owner or an admin turns it on in the board's Settings, under MCP)")
        } else if !access.can(Permission::McpRead) {
            Some("your role on this board doesn't include MCP access")
        } else if ctx.bearer.access != TokenAccess::Write {
            Some("this connection is read only (reconnect with write access)")
        } else if !access.can(Permission::McpWrite) {
            Some("your role on this board can read through MCP but not make changes")
        } else if !ctx.bearer.verified {
            Some("verify your email address on SandHouse before making changes")
        } else {
            None
        };
        boards.push(json!({
            "id": board.id,
            "name": board.name,
            "your_role": access.role_name,
            "mcp": if enabled { "on" } else { "off" },
            "can_read": can_read,
            "can_write": can_write,
            "cant_write_because": cant_write_because,
            "url": ctx.url(format!("/boards/{}", board.id)),
        }));
    }
    let connection = if ctx.bearer.access == TokenAccess::Write { "read and write" } else { "read only" };
    Ok(json!({ "connection": connection, "boards": boards }))
}

async fn get_board(ctx: &Ctx<'_>, args: BoardArgs) -> ToolResult {
    let access = ctx.board(args.board_id, Need::Read).await?;
    let db = &ctx.state.db;
    let Some(board) = db::boards::find(db, Some(ctx.user()), args.board_id).await? else {
        return refused("no such board");
    };
    let spaces = db::spaces::list(db, args.board_id, ctx.user()).await?;
    let members = db::boards::settings(db, args.board_id).await?.map(|settings| settings.members).unwrap_or_default();
    Ok(json!({
        "id": board.id,
        "name": board.name,
        "description": board.description,
        "your_role": access.role_name,
        "your_permissions": access.permissions.to_slugs(),
        "spaces": spaces.iter().map(|space| json!({
            "id": space.id,
            "kind": space.kind.slug(),
            "title": space.title,
            "private": space.private,
            "visibility": space.visibility().slug(),
            "contents": space.summary(),
        })).collect::<Vec<_>>(),
        "members": members.iter().map(|member| json!({
            "username": member.user.username,
            "role": member.access.role_name,
        })).collect::<Vec<_>>(),
        "url": ctx.url(format!("/boards/{}", board.id)),
    }))
}

#[derive(Deserialize)]
struct CreateSpace {
    board_id: Uuid,
    kind: String,
    title: Option<String>,
    emoji: Option<String>,
    #[serde(default)]
    private: bool,
}

async fn create_space(ctx: &Ctx<'_>, args: CreateSpace) -> ToolResult {
    // A private one is the caller's own, so their role needn't allow it.
    // Checked before the kind, as ever; the action's own check is then free.
    let access = ctx.actor.reach(args.board_id).await?;
    ctx.actor.allow(access, Need::Write(Permission::Spaces), args.private)?;
    let Some(kind) = SpaceKind::from_slug(&args.kind) else {
        return refused(one_of::<SpaceKind>("kind"));
    };
    let title = args.title.unwrap_or_default();
    let space = actions::spaces::create(&ctx.actor, args.board_id, kind, &title, args.emoji, args.private).await?;
    Ok(json!({
        "id": space.id,
        "kind": space.kind.slug(),
        "title": space.title,
        "private": space.private,
        "url": ctx.url(format!("/boards/{}/s/{}", args.board_id, space.id)),
    }))
}

#[derive(Deserialize)]
struct SearchArgs {
    board_id: Uuid,
    query: String,
}

async fn search(ctx: &Ctx<'_>, args: SearchArgs) -> ToolResult {
    ctx.board(args.board_id, Need::Read).await?;
    let query = args.query.trim();
    if query.is_empty() {
        return refused("search for something");
    }
    let db = &ctx.state.db;
    let pages = db::pages::search(db, args.board_id, ctx.user(), query, 25).await?;
    let items = db::work_items::search(db, args.board_id, ctx.user(), query, 25).await?;
    Ok(json!({
        "pages": pages.iter().map(|page| json!({
            "id": page.id,
            "space_id": page.space_id,
            "title": page.title,
            "snippet": page.snippet,
        })).collect::<Vec<_>>(),
        "work_items": items.iter().map(|(number, title, state)| json!({
            "number": number,
            "title": title,
            "state": state.slug(),
        })).collect::<Vec<_>>(),
    }))
}

fn space_json(ctx: &Ctx<'_>, space: &Space) -> Value {
    json!({
        "id": space.id,
        "kind": space.kind.slug(),
        "title": space.title,
        "emoji": space.emoji,
        "private": space.private,
        "visibility": space.visibility().slug(),
        "url": ctx.url(format!("/boards/{}/s/{}", space.board_id, space.id)),
    })
}

#[derive(Deserialize)]
struct UpdateSpace {
    board_id: Uuid,
    space_id: Uuid,
    title: Option<String>,
    emoji: Option<String>,
}

async fn update_space(ctx: &Ctx<'_>, args: UpdateSpace) -> ToolResult {
    if args.title.is_none() && args.emoji.is_none() {
        return refused("give a new title, an emoji, or both");
    }
    ctx.within(args.board_id, Holder::Space(args.space_id), Need::Read).await?;
    let space = live_space(ctx, args.board_id, args.space_id, &SpaceKind::ALL).await?;
    let title = args.title.unwrap_or_else(|| space.title.clone());
    // Left out keeps the emoji; "" goes back to the kind's icon.
    let emoji = args.emoji.or_else(|| space.emoji.clone());
    actions::spaces::update(&ctx.actor, args.board_id, args.space_id, &title, emoji).await?;
    let space = live_space(ctx, args.board_id, args.space_id, &SpaceKind::ALL).await?;
    Ok(space_json(ctx, &space))
}

#[derive(Deserialize)]
struct SetSpaceVisibility {
    board_id: Uuid,
    space_id: Uuid,
    visibility: String,
    #[serde(default)]
    members: Vec<String>,
}

async fn set_space_visibility(ctx: &Ctx<'_>, args: SetSpaceVisibility) -> ToolResult {
    let to = match args.visibility.as_str() {
        "private" => Visibility::Private,
        "board" => Visibility::Board,
        "public" => Visibility::Public,
        "members" => {
            if args.members.len() > Visibility::MAX_MEMBERS {
                return refused(format!("at most {} members", Visibility::MAX_MEMBERS));
            }
            Visibility::Members(members_named(ctx, args.board_id, &args.members).await?)
        }
        _ => return refused("`visibility` is one of private, members, board or public"),
    };
    actions::spaces::set_visibility(&ctx.actor, args.board_id, args.space_id, to).await?;
    let space = live_space(ctx, args.board_id, args.space_id, &SpaceKind::ALL).await?;
    Ok(space_json(ctx, &space))
}

#[derive(Deserialize)]
struct MoveSpace {
    board_id: Uuid,
    space_id: Uuid,
    before: Option<Uuid>,
}

async fn move_space(ctx: &Ctx<'_>, args: MoveSpace) -> ToolResult {
    if args.before == Some(args.space_id) {
        return refused("`before` is the space itself; give another space, or leave it out to put it last");
    }
    actions::spaces::place(&ctx.actor, args.board_id, args.space_id, args.before).await?;
    let spaces = db::spaces::list(&ctx.state.db, args.board_id, ctx.user()).await?;
    Ok(json!({
        "moved": args.space_id,
        "spaces": spaces.iter().map(|space| json!({ "id": space.id, "title": space.title })).collect::<Vec<_>>(),
    }))
}

#[derive(Deserialize)]
struct SpaceArgs {
    board_id: Uuid,
    space_id: Uuid,
}

async fn trash_space(ctx: &Ctx<'_>, args: SpaceArgs) -> ToolResult {
    actions::spaces::trash(&ctx.actor, args.board_id, args.space_id).await?;
    Ok(json!({ "trashed": args.space_id }))
}

async fn restore_space(ctx: &Ctx<'_>, args: SpaceArgs) -> ToolResult {
    actions::spaces::restore(&ctx.actor, args.board_id, args.space_id).await?;
    let space = live_space(ctx, args.board_id, args.space_id, &SpaceKind::ALL).await?;
    Ok(space_json(ctx, &space))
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
                "restore_with": "restore_file",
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
                "restore_with": "restore_file",
            }),
        ));
    }
    for quiz in db::study::trashed_quizzes(db, board, user).await? {
        trash.push((
            quiz.trashed_at,
            json!({
                "kind": "quiz",
                "id": quiz.id,
                "deck_id": quiz.deck_id,
                "deck_title": quiz.deck_title,
                "space_id": quiz.space_id,
                "title": quiz.title,
                "questions": quiz.questions,
                "trashed_at": quiz.trashed_at,
                "trashed_by": by(&quiz.trashed_by),
                "restore_with": "restore_file",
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
                "restore_with": "restore_file",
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
                "restore_with": "restore_file",
            }),
        ));
    }
    for doc in db::latex::trashed(db, board, user).await? {
        trash.push((
            doc.trashed_at,
            json!({
                "kind": "latex",
                "id": doc.id,
                "space_id": doc.space_id,
                "space_title": doc.space_title,
                "title": doc.title,
                "trashed_at": doc.trashed_at,
                "trashed_by": by(&doc.trashed_by),
                "restore_with": "restore_file",
            }),
        ));
    }
    for folder in db::space_docs::trashed_folders(db, board, user).await? {
        trash.push((
            folder.trashed_at,
            json!({
                "kind": "folder",
                "id": folder.id,
                "space_id": folder.space_id,
                "space_title": folder.space_title,
                "title": folder.title,
                "trashed_at": folder.trashed_at,
                "trashed_by": by(&folder.trashed_by),
                "restore_with": "restore_file",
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
