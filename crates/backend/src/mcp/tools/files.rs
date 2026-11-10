//! Space documents as files (`models::space_doc`): list them, read one,
//! write one whole or change part of it, make one. A write merges with
//! what others changed since the version read, as two people editing at
//! once do, so nobody's work is lost. Decks, quizzes, diagrams and
//! presentations so far; the other kinds follow
//! (docs/plans/document-store.md).

use std::collections::{HashMap, HashSet};

use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Ctx, Tool, ToolResult, board_id, live_space, object, refused, space_id, uuid};
use crate::{
    actions::{self, Need},
    db::{self, space_docs::Read},
};
use models::space_doc::{self, Kind, file_name};

/// What each kind's files are, for the tools' descriptions.
/// How to write each kind, for `create_file`'s content.
fn guides() -> String {
    let guides = space_doc::kinds().iter().map(|kind| kind.guide()).filter(|guide| !guide.is_empty());
    let mut text = "The file's text, as read_file gives one. ".to_owned();
    text.push_str(&guides.collect::<Vec<_>>().join(" "));
    text
}

fn kinds_help() -> String {
    space_doc::kinds()
        .iter()
        .map(|kind| format!("`.{}` ({})", kind.extension(), kind.name()))
        .collect::<Vec<_>>()
        .join(", ")
}

pub(super) const TOOLS: &[Tool] = &[
    Tool {
        name: "list_files",
        run: handler!(list_files),
        title: "List files",
        description: "The files in a board's spaces (or one space), as paths `<space>/<title>.<extension>`, with their ids. Decks are `.sdek`, quizzes `.squiz`, diagrams `.sdiag`, presentations `.sslides` (JSON).",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id(), "space_id": space_id("Only this space.") }), &["board_id"]),
    },
    Tool {
        name: "read_file",
        run: handler!(read_file),
        title: "Read a file",
        description: "A file's text, and the version to pass back when writing it.",
        writes: false,
        destructive: false,
        schema: || {
            object(json!({ "board_id": board_id(), "file_id": uuid("The file's id.") }), &["board_id", "file_id"])
        },
    },
    Tool {
        name: "write_file",
        run: handler!(write_file),
        title: "Write a file",
        description: "Replaces a file's text with `content`, as from `read_file`. Pass the `version` you read: changes others made since are kept. Items keep their `id`s; new ones may leave it out.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "file_id": uuid("The file's id."),
                    "version": { "type": "string", "description": "From read_file." },
                    "content": { "type": "string" },
                }),
                &["board_id", "file_id", "version", "content"],
            )
        },
    },
    Tool {
        name: "edit_file",
        run: handler!(edit_file),
        title: "Edit a file",
        description: "Replaces `old_string` with `new_string` in a file's text. `old_string` must appear exactly once.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "file_id": uuid("The file's id."),
                    "old_string": { "type": "string" },
                    "new_string": { "type": "string" },
                }),
                &["board_id", "file_id", "old_string", "new_string"],
            )
        },
    },
    Tool {
        name: "create_file",
        run: handler!(create_file),
        title: "Make a file",
        description: "Adds a file to a space. `kind` is the file's extension; `content` its text, as `read_file` gives one. A quiz goes in a deck: give its `parent_id`.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "space_id": space_id("The space."),
                    "kind": { "type": "string", "description": kinds_help() },
                    "parent_id": uuid("For a quiz: its deck."),
                    "content": { "type": "string", "description": guides() },
                }),
                &["board_id", "space_id", "kind", "content"],
            )
        },
    },
    Tool {
        name: "duplicate_file",
        run: handler!(duplicate_file),
        title: "Copy a file",
        description: "Copies a file into its space, as \"Copy of …\", and returns the copy's id.",
        writes: true,
        destructive: false,
        schema: || {
            object(json!({ "board_id": board_id(), "file_id": uuid("The file's id.") }), &["board_id", "file_id"])
        },
    },
    Tool {
        name: "trash_file",
        run: handler!(trash_file),
        title: "Move a file to the trash",
        description: "Moves a file (and what's in it: a deck's quizzes) to the board's trash, where members can restore it.",
        writes: true,
        destructive: true,
        schema: || {
            object(json!({ "board_id": board_id(), "file_id": uuid("The file's id.") }), &["board_id", "file_id"])
        },
    },
    Tool {
        name: "restore_file",
        run: handler!(restore_file),
        title: "Restore a file from the trash",
        description: "Takes a file out of the board's trash.",
        writes: true,
        destructive: false,
        schema: || {
            object(json!({ "board_id": board_id(), "file_id": uuid("The file's id.") }), &["board_id", "file_id"])
        },
    },
];

#[derive(Deserialize)]
struct ListFiles {
    board_id: Uuid,
    space_id: Option<Uuid>,
}

async fn list_files(ctx: &Ctx<'_>, args: ListFiles) -> ToolResult {
    ctx.board(args.board_id, Need::Read).await?;
    let db = &ctx.state.db;
    let spaces: Vec<_> = db::spaces::list(db, args.board_id, ctx.user())
        .await?
        .into_iter()
        .filter(|space| args.space_id.is_none_or(|id| id == space.id))
        .collect();
    if let Some(id) = args.space_id
        && spaces.is_empty()
    {
        live_space(ctx, args.board_id, id, &[]).await?;
    }
    let titles: HashMap<Uuid, &str> = spaces.iter().map(|space| (space.id, space.title.as_str())).collect();
    let ids: Vec<Uuid> = spaces.iter().map(|space| space.id).collect();
    let mut taken: HashMap<Uuid, HashSet<String>> = HashMap::new();
    let files: Vec<Value> = db::space_docs::listed(db, args.board_id, &ids)
        .await?
        .into_iter()
        .map(|file| {
            let name = file_name(&file.title, file.kind.extension(), taken.entry(file.space).or_default());
            json!({
                "id": file.id,
                "path": format!("{}/{name}", titles.get(&file.space).copied().unwrap_or_default().replace('/', "-")),
                "space_id": file.space,
                "updated_at": file.updated_at,
            })
        })
        .collect();
    Ok(json!({ "files": files }))
}

#[derive(Deserialize)]
struct FileArgs {
    board_id: Uuid,
    file_id: Uuid,
}

fn as_file(read: &Read, id: Uuid) -> Value {
    json!({
        "id": id,
        "kind": read.kind.extension(),
        "space_id": read.space,
        "in_trash": !read.live,
        "version": read.version,
        "content": read.kind.render(&read.value),
    })
}

async fn read_file(ctx: &Ctx<'_>, args: FileArgs) -> ToolResult {
    let read = actions::space_docs::read(&ctx.actor, args.board_id, args.file_id).await?;
    Ok(as_file(&read, args.file_id))
}

#[derive(Deserialize)]
struct WriteFile {
    board_id: Uuid,
    file_id: Uuid,
    version: String,
    content: String,
}

/// The file's text as the kind's JSON, refused if it doesn't read.
fn unrendered(kind: &dyn Kind, text: &str) -> Result<Value, super::ToolError> {
    kind.unrender(text).or_else(|err| refused(err.0))
}

async fn write_file(ctx: &Ctx<'_>, args: WriteFile) -> ToolResult {
    let read = actions::space_docs::read(&ctx.actor, args.board_id, args.file_id).await?;
    let value = unrendered(read.kind, &args.content)?;
    let version =
        actions::space_docs::write(&ctx.actor, args.board_id, args.file_id, Some(&args.version), value).await?;
    Ok(json!({ "id": args.file_id, "version": version }))
}

#[derive(Deserialize)]
struct EditFile {
    board_id: Uuid,
    file_id: Uuid,
    old_string: String,
    new_string: String,
}

async fn edit_file(ctx: &Ctx<'_>, args: EditFile) -> ToolResult {
    let read = actions::space_docs::read(&ctx.actor, args.board_id, args.file_id).await?;
    let text = read.kind.render(&read.value);
    let edited = match text.matches(&args.old_string).count() {
        0 => return refused("old_string isn't in the file; read it again"),
        1 => text.replacen(&args.old_string, &args.new_string, 1),
        n => return refused(format!("old_string is in the file {n} times; give more around it")),
    };
    let value = unrendered(read.kind, &edited)?;
    // From the version just read: anything changed since then stays.
    let version =
        actions::space_docs::write(&ctx.actor, args.board_id, args.file_id, Some(&read.version), value).await?;
    Ok(json!({ "id": args.file_id, "version": version }))
}

#[derive(Deserialize)]
struct CreateFile {
    board_id: Uuid,
    space_id: Uuid,
    parent_id: Option<Uuid>,
    kind: String,
    content: String,
}

async fn create_file(ctx: &Ctx<'_>, args: CreateFile) -> ToolResult {
    let name = args.kind.trim_start_matches('.');
    let Some(kind) = space_doc::kinds().iter().copied().find(|kind| kind.extension() == name || kind.name() == name)
    else {
        return refused(format!("no kind of file called {name}; there are {}", kinds_help()));
    };
    live_space(ctx, args.board_id, args.space_id, kind.spaces()).await?;
    let value = unrendered(kind, &args.content)?;
    let id = actions::space_docs::create(&ctx.actor, args.board_id, args.space_id, args.parent_id, kind, value).await?;
    read_file(ctx, FileArgs { board_id: args.board_id, file_id: id }).await
}

async fn trash_file(ctx: &Ctx<'_>, args: FileArgs) -> ToolResult {
    actions::space_docs::trash(&ctx.actor, args.board_id, args.file_id).await?;
    Ok(json!({ "trashed": args.file_id }))
}

async fn restore_file(ctx: &Ctx<'_>, args: FileArgs) -> ToolResult {
    actions::space_docs::restore(&ctx.actor, args.board_id, args.file_id).await?;
    Ok(json!({ "restored": args.file_id }))
}

async fn duplicate_file(ctx: &Ctx<'_>, args: FileArgs) -> ToolResult {
    let id = actions::space_docs::duplicate(&ctx.actor, args.board_id, args.file_id).await?;
    Ok(json!({ "id": id }))
}
