//! Pages, in pages spaces, wikis and study spaces (as notes): listing,
//! reading and writing them, who sees them, copying, moving, the trash and
//! their history.

use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    Ctx, Tool, ToolError, ToolResult, board_id, by, live_space, members_named, object, refused, space_id, uuid,
};
use crate::{
    actions::{self, Need},
    db::{self, spaces::Holder},
};
use models::{
    board::Permission,
    page::{DiffKind, Page, PageLimit, Saved},
    space::{SpaceKind, Visibility, clean_emoji},
};

/// At most this many revisions in `page_history`, newest first.
const MAX_REVISIONS: usize = 200;

pub(super) const TOOLS: &[Tool] = &[
    Tool {
        name: "list_pages",
        run: handler!(list_pages),
        title: "List pages",
        description: "The pages on a board, or in one space: id, title and parent_id (pages nest), not their text. Use read_page for that. \
Pages with is_template true are templates: create_page makes new pages from them with `template`.",
        writes: false,
        destructive: false,
        schema: || {
            object(
                json!({ "board_id": board_id(), "space_id": space_id("Only pages in this space (a pages space, wiki or study space).") }),
                &["board_id"],
            )
        },
    },
    Tool {
        name: "read_page",
        run: handler!(read_page),
        title: "Read a page",
        description: "A page's title and Markdown body.",
        writes: false,
        destructive: false,
        schema: || {
            object(json!({ "board_id": board_id(), "page_id": uuid("The page's id.") }), &["board_id", "page_id"])
        },
    },
    Tool {
        name: "create_page",
        run: handler!(create_page),
        title: "Write a new page",
        description: "Adds a page to a pages space, wiki or study space (as a note), optionally under another page. The body is Markdown; wiki pages link to each other with [[Page title]]. \
Link to anything on the board by id with [](item:<kind>/<id>), kind one of page, work-item, diagram, slides or deck: it shows that thing's title as it is now, to whoever may see it (put words in the brackets to show those instead). \
To show it in place instead (a diagram's drawing, a presentation's first slide), embed it: ![](item:<kind>/<id>) on a line of its own. \
With `template` (a page's id, usually one list_pages marks is_template), the page is made from that page instead: a copy of it and the pages under it, \
{{date}}, {{time}} (UTC) and {{me}} in them filled in; a title or body given replaces the template's, and emoji and parent_id still apply.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "space_id": space_id("The space to add it to."),
                    "title": { "type": "string", "maxLength": Page::MAX_TITLE, "description": "Required unless there's a template." },
                    "template": uuid("A page to make this one from (see list_pages' is_template), on the same board."),
                    "body": { "type": "string", "maxLength": Page::MAX_BODY, "description": "Markdown." },
                    "emoji": { "type": "string", "description": "One emoji, shown as the page's icon in place of the page icon." },
                    "parent_id": uuid("A page in the same space to put it under."),
                }),
                &["board_id", "space_id"],
            )
        },
    },
    Tool {
        name: "update_page",
        run: handler!(update_page),
        title: "Edit a page",
        description: "Changes a page's title, its icon, whether it's a template, or its body: replaced, or added to the end with mode \"append\". Each edit to the title or body is kept in the page's history. \
A title change or an append goes onto the page as it is when saved, so it never undoes anyone's typing. With `version` from read_page, it's refused if someone has saved since: read it again and retry.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "page_id": uuid("The page's id."),
                    "title": { "type": "string", "maxLength": Page::MAX_TITLE },
                    "body": { "type": "string", "maxLength": Page::MAX_BODY, "description": "Markdown." },
                    "mode": { "type": "string", "enum": ["replace", "append"], "default": "replace", "description": "Whether body replaces the page's text or is added after it." },
                    "emoji": { "type": "string", "description": "One emoji for the page's icon, or \"\" for the usual page icon." },
                    "is_template": { "type": "boolean", "description": "Make it a template (new pages can be made from it), or stop it being one." },
                    "version": { "type": "integer", "description": "The version read_page gave; leave out to edit whatever's there." },
                }),
                &["board_id", "page_id"],
            )
        },
    },
    Tool {
        name: "trash_page",
        run: handler!(trash_page),
        title: "Move a page to the trash",
        description: "Moves a page, with the pages under it, to the board's trash, where members can restore it.",
        writes: true,
        destructive: true,
        schema: || {
            object(json!({ "board_id": board_id(), "page_id": uuid("The page's id.") }), &["board_id", "page_id"])
        },
    },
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

#[derive(Deserialize)]
struct ListPages {
    board_id: Uuid,
    space_id: Option<Uuid>,
}

async fn list_pages(ctx: &Ctx<'_>, args: ListPages) -> ToolResult {
    ctx.board(args.board_id, Need::Read).await?;
    let pages = db::pages::list(&ctx.state.db, args.board_id, ctx.user()).await?;
    let pages: Vec<Value> = pages
        .iter()
        .filter(|page| args.space_id.is_none_or(|space| page.space_id == space))
        .map(|page| {
            json!({
                "id": page.id,
                "space_id": page.space_id,
                "parent_id": page.parent_id,
                "title": page.display_title(),
                "emoji": page.emoji,
                "is_template": page.is_template,
                "updated_at": page.updated_at,
            })
        })
        .collect();
    Ok(json!({ "pages": pages }))
}

#[derive(Deserialize)]
struct PageArgs {
    board_id: Uuid,
    page_id: Uuid,
}

async fn read_page(ctx: &Ctx<'_>, args: PageArgs) -> ToolResult {
    ctx.within(args.board_id, Holder::Page(args.page_id), Need::Read).await?;
    page_now(ctx, args.board_id, args.page_id).await
}

fn page_json(ctx: &Ctx<'_>, page: &Page) -> Value {
    json!({
        "id": page.id,
        "space_id": page.space_id,
        "parent_id": page.parent_id,
        "title": page.title,
        "emoji": page.emoji,
        "is_template": page.is_template,
        // Its own limit on who sees it (`set_page_visibility`): none,
        // private, members or board.
        "limit": page.limit.map_or("none", |limit| match limit {
            PageLimit::Private => "private",
            PageLimit::Members => "members",
            PageLimit::Board => "board",
        }),
        "body": page.body,
        "updated_at": page.updated_at,
        "updated_by": page.updated_by.as_ref().and_then(|user| user.username.clone()),
        "in_trash": page.trashed_at.is_some(),
        "version": page.version,
        "url": ctx.url(format!("/boards/{}/pages/{}", page.board_id, page.id)),
    })
}

/// The page, if it's on the board.
async fn find_page(ctx: &Ctx<'_>, board: Uuid, page: Uuid) -> Result<Page, ToolError> {
    match db::pages::find(&ctx.state.db, board, page).await? {
        Some(page) => Ok(page),
        None => refused("no such page on this board"),
    }
}

/// The page as it is now, for answers.
async fn page_now(ctx: &Ctx<'_>, board: Uuid, page: Uuid) -> ToolResult {
    Ok(page_json(ctx, &find_page(ctx, board, page).await?))
}

#[derive(Deserialize)]
struct CreatePage {
    board_id: Uuid,
    space_id: Uuid,
    title: Option<String>,
    body: Option<String>,
    emoji: Option<String>,
    parent_id: Option<Uuid>,
    template: Option<Uuid>,
}

async fn create_page(ctx: &Ctx<'_>, args: CreatePage) -> ToolResult {
    ctx.within(args.board_id, Holder::Space(args.space_id), Need::Write(Permission::Edit)).await?;
    live_space(ctx, args.board_id, args.space_id, &[SpaceKind::Pages, SpaceKind::Wiki, SpaceKind::Study]).await?;
    let id = match args.template {
        Some(template) => {
            let id = actions::pages::create_from_template(
                &ctx.actor,
                args.board_id,
                template,
                args.space_id,
                args.parent_id,
                None,
            )
            .await?;
            // What was given goes over the template's.
            if args.title.is_some() || args.body.is_some() {
                let page = find_page(ctx, args.board_id, id).await?;
                let title = args.title.as_deref().unwrap_or(&page.title);
                let body = args.body.as_deref().unwrap_or(&page.body);
                actions::pages::save(&ctx.actor, args.board_id, id, None, title, body).await?;
            }
            id
        }
        None => {
            let Some(title) = args.title.as_deref() else {
                return refused("give the page a title, or a template to make it from");
            };
            let body = args.body.as_deref().unwrap_or_default();
            actions::pages::create(&ctx.actor, args.board_id, args.space_id, args.parent_id, title, body).await?
        }
    };
    if args.emoji.as_deref().is_some_and(|emoji| !emoji.trim().is_empty()) {
        actions::pages::set_emoji(&ctx.actor, args.board_id, id, args.emoji.as_deref()).await?;
    }
    page_now(ctx, args.board_id, id).await
}

#[derive(Deserialize)]
struct UpdatePage {
    board_id: Uuid,
    page_id: Uuid,
    title: Option<String>,
    body: Option<String>,
    #[serde(default)]
    mode: BodyMode,
    version: Option<i32>,
    /// `""` for the usual page icon.
    emoji: Option<String>,
    is_template: Option<bool>,
}

#[derive(Deserialize, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
enum BodyMode {
    #[default]
    Replace,
    Append,
}

/// A partial edit or an append, made whole and saved by the app's action
/// over the version it was made from. If someone saved in between, it's
/// made again from theirs (or, given `version`, refused). The icon and
/// being a template are set after the text, and only once it's saved, so
/// a refusal changes nothing.
async fn update_page(ctx: &Ctx<'_>, args: UpdatePage) -> ToolResult {
    ctx.within(args.board_id, Holder::Page(args.page_id), Need::Write(Permission::Edit)).await?;
    if args.title.is_none() && args.body.is_none() && args.emoji.is_none() && args.is_template.is_none() {
        return refused("give a new title, an emoji, is_template, a body, or any of them");
    }
    // Checked before anything is written; `set_emoji` checks it again.
    if let Some(emoji) = args.emoji.as_deref().map(str::trim).filter(|emoji| !emoji.is_empty()) {
        clean_emoji(emoji).map_err(ToolError::Refused)?;
    }
    if args.title.is_some() || args.body.is_some() {
        save_page_text(ctx, &args).await?;
    }
    if let Some(emoji) = &args.emoji {
        actions::pages::set_emoji(&ctx.actor, args.board_id, args.page_id, Some(emoji)).await?;
    }
    if let Some(template) = args.is_template {
        actions::pages::set_template(&ctx.actor, args.board_id, args.page_id, template).await?;
    }
    page_now(ctx, args.board_id, args.page_id).await
}

/// `update_page`'s new title and body, saved over the version they were
/// made from, again from theirs if someone saved in between.
async fn save_page_text(ctx: &Ctx<'_>, args: &UpdatePage) -> Result<(), ToolError> {
    /// How many times someone else's save gets in first before giving up.
    const TRIES: usize = 3;
    let changed_since =
        |version: i32| format!("someone has saved this page since version {version}; read it again and retry");
    for _ in 0..TRIES {
        let page = find_page(ctx, args.board_id, args.page_id).await?;
        if page.trashed_at.is_some() {
            return refused("that page is in the trash; a member can restore it first");
        }
        if let Some(version) = args.version
            && version != page.version
        {
            return refused(changed_since(version));
        }
        let title = args.title.as_deref().map_or(page.title.as_str(), str::trim).to_owned();
        let body = match (&args.body, &args.mode) {
            (None, _) => page.body.clone(),
            (Some(body), BodyMode::Replace) => body.clone(),
            (Some(more), BodyMode::Append) if page.body.trim().is_empty() => more.clone(),
            (Some(more), BodyMode::Append) => format!("{}\n\n{more}", page.body.trim_end()),
        };
        match actions::pages::save(&ctx.actor, args.board_id, args.page_id, Some(page.version), &title, &body).await? {
            Saved::Saved { .. } => return Ok(()),
            Saved::Behind { .. } => {
                if let Some(version) = args.version {
                    return refused(changed_since(version));
                }
            }
        }
    }
    refused("the page keeps changing as people edit it; try again in a moment")
}

async fn trash_page(ctx: &Ctx<'_>, args: PageArgs) -> ToolResult {
    actions::pages::trash(&ctx.actor, args.board_id, args.page_id).await?;
    Ok(json!({ "trashed": args.page_id }))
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
            Some(Visibility::Members(members_named(ctx, args.board_id, &args.members).await?))
        }
        _ => return refused("`limit` is one of none, private, members or board"),
    };
    actions::pages::set_visibility(&ctx.actor, args.board_id, args.page_id, to).await?;
    page_now(ctx, args.board_id, args.page_id).await
}
