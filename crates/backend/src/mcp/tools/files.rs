//! Space documents as files (`models::space_doc`), every kind of them:
//! pages, decks and quizzes, diagrams, presentations, LaTeX documents.
//! List them, read one, write one whole or change part of it, make, copy
//! and move one, the trash, and each one's history. A write merges with
//! what others changed since the version read, as two people editing at
//! once do, so nobody's work is lost (docs/plans/document-store.md).
//!
//! A LaTeX document (`.stex`) is one file holding its text files. With a
//! `path`, the tools work on one file in it instead, as it is (a text
//! file's text without JSON's escaping, an uploaded figure's bytes),
//! through `actions::latex`.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    Ctx, Effect, Tool, ToolError, ToolResult, board_id, by, images::decode, latex::build_json, live_space, object,
    refused, space_id, uuid,
};
use crate::{
    actions::{self, Need},
    db::{
        self,
        latex::Stored,
        space_docs::{Listed, Read},
    },
};
use models::{
    folder::FOLDER,
    latex::{LATEX, MAX_UPLOAD, clean_path},
    page::{DiffKind, PAGE, line_diff},
    space_doc::{self, Kind, file_name},
};

/// At most this many versions in `file_history`, newest first.
const MAX_VERSIONS: usize = 200;

/// How to write each kind, for `create_file`'s content.
fn guides() -> String {
    let guides = space_doc::kinds().iter().map(|kind| kind.guide()).filter(|guide| !guide.is_empty());
    let mut text = "The file's text, as read_file gives one. ".to_owned();
    text.push_str(&guides.collect::<Vec<_>>().join(" "));
    text
}

/// What each kind's files are, for the tools' descriptions.
fn kinds_help() -> String {
    space_doc::kinds()
        .iter()
        .map(|kind| match is_folder(*kind) {
            true => "folder".to_owned(),
            false => format!("`.{}` ({})", kind.extension(), kind.name()),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn file_id() -> Value {
    uuid("The file's id, from list_files.")
}

fn path() -> Value {
    json!({ "type": "string", "maxLength": 300, "description": "For a LaTeX document (.stex) only: one of its files, e.g. main.tex, chapters/intro.tex or figures/plot.png." })
}

pub(super) const TOOLS: &[Tool] = &[
    Tool {
        name: "list_files",
        run: handler!(list_files),
        title: "List files",
        description: "The files in a board's spaces (or one space), as paths `<space>/<title>.<extension>`, with their ids. \
Folders end in `/`; what's in one is under its path, with its parent_id, as is what's in another file: a page under a page at `<space>/<page>/<title>.smd`, a deck's quizzes at `<space>/<deck>/<quiz>.squiz`. \
Pages are `.smd` (Markdown); decks `.sdek`, quizzes `.squiz`, diagrams `.sdiag`, presentations `.sslides` and LaTeX documents `.stex` (JSON).",
        effect: Effect::Read,
        schema: || object(json!({ "board_id": board_id(), "space_id": space_id("Only this space.") }), &["board_id"]),
    },
    Tool {
        name: "read_file",
        run: handler!(read_file),
        title: "Read a file",
        description: "A file's text, and the version to pass back when writing it. A LaTeX document (.stex) also lists its uploaded files and how its last compile went. \
With `path`, one file of a LaTeX document instead: a text file's text as it is, or an uploaded file's size and an address to fetch it from.",
        effect: Effect::Read,
        schema: || {
            object(json!({ "board_id": board_id(), "file_id": file_id(), "path": path() }), &["board_id", "file_id"])
        },
    },
    Tool {
        name: "write_file",
        run: handler!(write_file),
        title: "Write a file",
        description: "Replaces a file's text with `content`, as from `read_file`. Pass the `version` you read: changes others made since are kept. Items keep their `id`s; new ones may leave it out. \
With `path`, writes one file of a LaTeX document (.stex) whole instead, making it (and its folders) if it isn't there: `content` for a text file, or `data` (base64) for a figure, PDF or font; no version needed. \
A LaTeX text file is removed or renamed by writing the whole .stex without it, or with its new path.",
        effect: Effect::Write,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "file_id": file_id(),
                    "version": { "type": "string", "description": "From read_file. Needed unless there's a path." },
                    "content": { "type": "string" },
                    "path": path(),
                    "data": { "type": "string", "description": "With path: the file's bytes as standard base64 (or a data: URL), for a binary file. Up to 20 MB." },
                }),
                &["board_id", "file_id"],
            )
        },
    },
    Tool {
        name: "edit_file",
        run: handler!(edit_file),
        title: "Edit a file",
        description: "Replaces `old_string` with `new_string` in a file's text. `old_string` must appear exactly once. \
With `path`, in that text file of a LaTeX document (.stex), as it is (no JSON escaping).",
        effect: Effect::Write,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "file_id": file_id(),
                    "old_string": { "type": "string" },
                    "new_string": { "type": "string" },
                    "path": path(),
                }),
                &["board_id", "file_id", "old_string", "new_string"],
            )
        },
    },
    Tool {
        name: "create_file",
        run: handler!(create_file),
        title: "Make a file",
        description: "Adds a file to a space. `kind` is the file's extension; `content` its text, as `read_file` gives one. \
For a folder, `kind` is \"folder\" and `content` its name. Anything but a quiz may go in a folder in the same space (`parent_id`); a quiz goes in a deck: give its `parent_id`. A page may also go under another page. \
With `template_id` (any page, usually one marked `template: true`), a page is made from that page: a copy of it and the pages under it, {{date}}, {{time}} (UTC) and {{me}} in them filled in; `content`, if given, then replaces its text. \
In Markdown (pages, cards, slides), link to anything on the board with [](item:<kind>/<id>), kind one of page, work-item, diagram, slides or deck: it shows that thing's title as it is now (words in the brackets show instead). \
To show it in place (a diagram's drawing, a presentation's first slide), embed it: ![](item:<kind>/<id>) on a line of its own.",
        effect: Effect::Write,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "space_id": space_id("The space."),
                    "kind": { "type": "string", "description": kinds_help() },
                    "parent_id": uuid("A folder in the same space to put it in. For a quiz: its deck. For a page: a page or folder."),
                    "template_id": uuid("For a page: a page to make it from, on the same board."),
                    "content": { "type": "string", "description": guides() },
                }),
                &["board_id", "space_id", "kind"],
            )
        },
    },
    Tool {
        name: "duplicate_file",
        run: handler!(duplicate_file),
        title: "Copy a file",
        description: "Copies a file into its space, as \"Copy of …\", and returns the copy's id. A page's copy (\"… (copy)\") takes the pages under it along, and goes right after it; a LaTeX document's, its uploaded files.",
        effect: Effect::Write,
        schema: || object(json!({ "board_id": board_id(), "file_id": file_id() }), &["board_id", "file_id"]),
    },
    Tool {
        name: "move_file",
        run: handler!(move_file),
        title: "Move a file",
        description: "Moves a file or folder, with what's in it: into the folder `parent_id` (or a page under another page; left out, the top level), just before `before_id` there, or last if that's left out. \
With `space_id`, into that space on the same board instead of its own, if it holds the file's kind and that of everything in it (pages: a pages space or wiki); parent_id is then in that space. \
To reorder among siblings, give its current parent_id (from list_files). Nothing goes under itself or something in it; a quiz stays in its deck. \
With `path` and `to`, renames (moves) one file of a LaTeX document (.stex) instead, uploads too; if it's the main file, the new path is.",
        effect: Effect::Write,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "file_id": file_id(),
                    "space_id": space_id("Another space on the board to move it into; leave out to keep it in its own."),
                    "parent_id": uuid("The folder (or, for a page, page) to put it in, in the space it'll be in; leave out for the top level."),
                    "before_id": uuid("A file with that parent to put it just before; leave out to put it last."),
                    "path": path(),
                    "to": { "type": "string", "maxLength": 300, "description": "With path: its new path." },
                }),
                &["board_id", "file_id"],
            )
        },
    },
    Tool {
        name: "trash_file",
        run: handler!(trash_file),
        title: "Move a file to the trash",
        description: "Moves a file or folder, with what's in it (a folder's files, a deck's quizzes, the pages under a page), to the board's trash, where members can restore it. \
With `path`, deletes just that one file of a LaTeX document (.stex) instead: an uploaded file for good; a text file stays in the document's history. Not the main file.",
        effect: Effect::Destructive,
        schema: || {
            object(json!({ "board_id": board_id(), "file_id": file_id(), "path": path() }), &["board_id", "file_id"])
        },
    },
    Tool {
        name: "restore_file",
        run: handler!(restore_file),
        title: "Restore a file from the trash",
        description: "Takes a file or folder out of the board's trash (see list_trash), with what went in with it. One whose folder (or parent page) is still in the trash comes back at the top level.",
        effect: Effect::Write,
        schema: || object(json!({ "board_id": board_id(), "file_id": file_id() }), &["board_id", "file_id"]),
    },
    Tool {
        name: "file_history",
        run: handler!(file_history),
        title: "A file's history",
        description: "A file's versions, newest first; the first is the file as it is now. Each stretch of someone's editing is one: its version_id (for read_file_version and restore_file_version), the title then, who and when.",
        effect: Effect::Read,
        schema: || object(json!({ "board_id": board_id(), "file_id": file_id() }), &["board_id", "file_id"]),
    },
    Tool {
        name: "read_file_version",
        run: handler!(read_file_version),
        title: "Read an old version of a file",
        description: "A file's text as it was at a version (from file_history), with what that version changed from the one before: lines removed (\"- \") and added (\"+ \").",
        effect: Effect::Read,
        schema: || object(version_fields(), &["board_id", "file_id", "version_id"]),
    },
    Tool {
        name: "restore_file_version",
        run: handler!(restore_file_version),
        title: "Put a file back to a version",
        description: "Sets a file back to how it was at a version (from file_history). It's saved as a new version, so the history after it is kept and this can be undone the same way. \
It replaces what the file says now, including anyone's later edits.",
        effect: Effect::Destructive,
        schema: || object(version_fields(), &["board_id", "file_id", "version_id"]),
    },
];

fn version_fields() -> Value {
    json!({
        "board_id": board_id(),
        "file_id": file_id(),
        "version_id": uuid("A version's id, from file_history."),
    })
}

#[derive(Deserialize)]
struct ListFiles {
    board_id: Uuid,
    space_id: Option<Uuid>,
}

/// The files in `space` under `parent` (`None`: at its top), each followed
/// by those in it, as paths in `folder`.
fn list_in(
    under: &HashMap<(Uuid, Option<Uuid>), Vec<&Listed>>,
    space: Uuid,
    parent: Option<Uuid>,
    folder: &str,
    out: &mut Vec<Value>,
) {
    let Some(files) = under.get(&(space, parent)) else { return };
    let mut taken = HashSet::new();
    for file in files {
        // A folder's name has no extension, and its path ends in `/`.
        let (path, inside) = match is_folder(file.kind) {
            true => {
                let name = file_name(&file.title, "", &mut taken);
                (format!("{folder}/{name}/"), format!("{folder}/{name}"))
            }
            false => {
                let name = file_name(&file.title, file.kind.extension(), &mut taken);
                let path = format!("{folder}/{name}");
                let inside = path[..path.len() - file.kind.extension().len() - 1].to_owned();
                (path, inside)
            }
        };
        out.push(json!({
            "id": file.id,
            "path": path,
            "space_id": file.space,
            "parent_id": parent,
            "updated_at": file.updated_at,
        }));
        list_in(under, space, Some(file.id), &inside, out);
    }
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
    let ids: Vec<Uuid> = spaces.iter().map(|space| space.id).collect();
    let listed = db::space_docs::listed(db, args.board_id, &ids).await?;
    let present: HashSet<Uuid> = listed.iter().map(|file| file.id).collect();
    let mut under: HashMap<(Uuid, Option<Uuid>), Vec<&Listed>> = HashMap::new();
    for file in &listed {
        let parent = file.parent.filter(|parent| present.contains(parent));
        under.entry((file.space, parent)).or_default().push(file);
    }
    let mut files = Vec::new();
    for space in &spaces {
        list_in(&under, space.id, None, &space.title.replace('/', "-"), &mut files);
    }
    Ok(json!({ "files": files }))
}

#[derive(Deserialize)]
struct FileArgs {
    board_id: Uuid,
    file_id: Uuid,
}

#[derive(Deserialize)]
struct ReadFile {
    board_id: Uuid,
    file_id: Uuid,
    path: Option<String>,
}

fn is_latex(kind: &dyn Kind) -> bool {
    kind.name() == LATEX.name()
}

fn is_folder(kind: &dyn Kind) -> bool {
    kind.name() == FOLDER.name()
}

/// Refused unless the file is a LaTeX document, for `path`.
fn latex_only(read: &Read) -> Result<(), ToolError> {
    if is_latex(read.kind) {
        return Ok(());
    }
    refused(format!("path is for a LaTeX document's files; this is a .{}", read.kind.extension()))
}

/// Where the file opens on the site, for the kinds whose address is known.
fn file_url(ctx: &Ctx<'_>, board: Uuid, kind: &dyn Kind, id: Uuid) -> Option<String> {
    if kind.name() == PAGE.name() {
        Some(ctx.url(format!("/boards/{board}/pages/{id}")))
    } else if is_latex(kind) {
        Some(ctx.url(format!("/boards/{board}/latex/{id}")))
    } else {
        None
    }
}

fn as_file(ctx: &Ctx<'_>, board: Uuid, read: &Read, id: Uuid) -> Value {
    json!({
        "id": id,
        "kind": read.kind.extension(),
        "space_id": read.space,
        "parent_id": read.parent,
        "in_trash": !read.live,
        "version": read.version,
        "content": read.kind.render(&read.value),
        "url": file_url(ctx, board, read.kind, id),
    })
}

async fn read_file(ctx: &Ctx<'_>, args: ReadFile) -> ToolResult {
    let (board, id) = (args.board_id, args.file_id);
    let read = actions::space_docs::read(&ctx.actor, board, id).await?;
    if let Some(path) = args.path.as_deref() {
        latex_only(&read)?;
        return Ok(match actions::latex::read_stored(&ctx.actor, board, id, path).await? {
            Stored::Text(text) => json!({ "id": id, "path": clean_path(path), "text": text }),
            Stored::Object { size, .. } => json!({
                "id": id,
                "path": clean_path(path),
                "binary": true,
                "bytes": size,
                "url": ctx.url(format!(
                    "/api/boards/{board}/latex/{id}/raw?path={}",
                    url::form_urlencoded::byte_serialize(clean_path(path).as_bytes()).collect::<String>()
                )),
            }),
        });
    }
    let mut file = as_file(ctx, board, &read, id);
    if is_latex(read.kind) {
        let doc = actions::latex::get(&ctx.actor, board, id).await?;
        let uploads: Vec<Value> = doc
            .files
            .iter()
            .filter(|file| !file.text)
            .map(|file| json!({ "path": file.path, "bytes": file.size }))
            .collect();
        file["uploads"] = Value::Array(uploads);
        file["last_compile"] = json!(doc.build.as_ref().map(|build| build_json(ctx, board, id, build)));
    }
    Ok(file)
}

#[derive(Deserialize)]
struct WriteFile {
    board_id: Uuid,
    file_id: Uuid,
    version: Option<String>,
    content: Option<String>,
    path: Option<String>,
    data: Option<String>,
}

/// The file's text as the kind's JSON, refused if it doesn't read.
fn unrendered(kind: &dyn Kind, text: &str) -> Result<Value, ToolError> {
    kind.unrender(text).or_else(|err| refused(err.0))
}

async fn write_file(ctx: &Ctx<'_>, args: WriteFile) -> ToolResult {
    let (board, id) = (args.board_id, args.file_id);
    let read = actions::space_docs::read(&ctx.actor, board, id).await?;
    if let Some(path) = args.path.as_deref() {
        latex_only(&read)?;
        let bytes = match (args.content, args.data) {
            (Some(text), None) => text.into_bytes(),
            (None, Some(data)) => decode(&data, MAX_UPLOAD).or_else(refused)?,
            _ => return refused("give exactly one of content (a text file) or data (base64, a binary file)"),
        };
        let path = actions::latex::write_file(&ctx.actor, board, id, path, bytes).await?;
        return Ok(json!({ "id": id, "path": path, "written": true }));
    }
    if args.data.is_some() {
        return refused("data is for one file of a LaTeX document: give its path");
    }
    let (Some(version), Some(content)) = (args.version, args.content) else {
        return refused("give the file's content, and the version you read it at (from read_file)");
    };
    let value = unrendered(read.kind, &content)?;
    let version = actions::space_docs::write(&ctx.actor, board, id, Some(&version), value).await?;
    Ok(json!({ "id": id, "version": version }))
}

#[derive(Deserialize)]
struct EditFile {
    board_id: Uuid,
    file_id: Uuid,
    old_string: String,
    new_string: String,
    path: Option<String>,
}

/// `text` with `old` made `new`, refused unless `old` is in it once.
fn replace_once(text: &str, old: &str, new: &str) -> Result<String, ToolError> {
    match text.matches(old).count() {
        0 => refused("old_string isn't in the file; read it again"),
        1 => Ok(text.replacen(old, new, 1)),
        n => refused(format!("old_string is in the file {n} times; give more around it")),
    }
}

async fn edit_file(ctx: &Ctx<'_>, args: EditFile) -> ToolResult {
    let (board, id) = (args.board_id, args.file_id);
    let read = actions::space_docs::read(&ctx.actor, board, id).await?;
    let value = match args.path.as_deref() {
        // That text file's body edited in the document's JSON, so it's
        // written from the version read like any edit.
        Some(path) => {
            latex_only(&read)?;
            let path = clean_path(path);
            let mut value = read.value.clone();
            let file = value["files"]
                .as_array_mut()
                .and_then(|files| files.iter_mut().find(|file| file["path"] == path.as_str()));
            let Some(file) = file else {
                return refused(format!("there's no text file `{path}` in this document"));
            };
            let edited = replace_once(file["body"].as_str().unwrap_or_default(), &args.old_string, &args.new_string)?;
            file["body"] = Value::String(edited);
            value
        }
        None => {
            let edited = replace_once(&read.kind.render(&read.value), &args.old_string, &args.new_string)?;
            unrendered(read.kind, &edited)?
        }
    };
    // From the version just read: anything changed since then stays.
    let version = actions::space_docs::write(&ctx.actor, board, id, Some(&read.version), value).await?;
    Ok(json!({ "id": id, "version": version }))
}

#[derive(Deserialize)]
struct CreateFile {
    board_id: Uuid,
    space_id: Uuid,
    parent_id: Option<Uuid>,
    template_id: Option<Uuid>,
    kind: String,
    content: Option<String>,
}

async fn create_file(ctx: &Ctx<'_>, args: CreateFile) -> ToolResult {
    let (board, space) = (args.board_id, args.space_id);
    let name = args.kind.trim_start_matches('.');
    let Some(kind) = space_doc::kinds().iter().copied().find(|kind| kind.extension() == name || kind.name() == name)
    else {
        return refused(format!("no kind of file called {name}; there are {}", kinds_help()));
    };
    live_space(ctx, board, space, kind.spaces()).await?;
    let id = match args.template_id {
        Some(template) => {
            if kind.name() != PAGE.name() {
                return refused("only a page is made from a template");
            }
            let id =
                actions::pages::create_from_template(&ctx.actor, board, template, space, args.parent_id, None).await?;
            // What was given goes over the template's.
            if let Some(content) = &args.content {
                let value = unrendered(kind, content)?;
                actions::space_docs::write(&ctx.actor, board, id, None, value).await?;
            }
            id
        }
        None => {
            let Some(content) = &args.content else {
                return refused("give the file's content");
            };
            let value = unrendered(kind, content)?;
            actions::space_docs::create(&ctx.actor, board, space, args.parent_id, kind, value).await?
        }
    };
    read_file(ctx, ReadFile { board_id: board, file_id: id, path: None }).await
}

#[derive(Deserialize)]
struct PathArgs {
    board_id: Uuid,
    file_id: Uuid,
    path: Option<String>,
}

async fn trash_file(ctx: &Ctx<'_>, args: PathArgs) -> ToolResult {
    let (board, id) = (args.board_id, args.file_id);
    if let Some(path) = args.path.as_deref() {
        latex_only(&actions::space_docs::read(&ctx.actor, board, id).await?)?;
        actions::latex::delete_file(&ctx.actor, board, id, path).await?;
        return Ok(json!({ "id": id, "deleted": clean_path(path) }));
    }
    actions::space_docs::trash(&ctx.actor, board, id).await?;
    Ok(json!({ "trashed": id }))
}

async fn restore_file(ctx: &Ctx<'_>, args: FileArgs) -> ToolResult {
    actions::space_docs::restore(&ctx.actor, args.board_id, args.file_id).await?;
    Ok(json!({ "restored": args.file_id }))
}

async fn duplicate_file(ctx: &Ctx<'_>, args: FileArgs) -> ToolResult {
    let id = actions::space_docs::duplicate(&ctx.actor, args.board_id, args.file_id, None).await?;
    Ok(json!({ "id": id }))
}

#[derive(Deserialize)]
struct MoveFile {
    board_id: Uuid,
    file_id: Uuid,
    space_id: Option<Uuid>,
    parent_id: Option<Uuid>,
    before_id: Option<Uuid>,
    path: Option<String>,
    to: Option<String>,
}

async fn move_file(ctx: &Ctx<'_>, args: MoveFile) -> ToolResult {
    let (board, id) = (args.board_id, args.file_id);
    match (args.path.as_deref(), args.to.as_deref()) {
        (Some(from), Some(to)) => {
            latex_only(&actions::space_docs::read(&ctx.actor, board, id).await?)?;
            let path = actions::latex::rename_file(&ctx.actor, board, id, from, to).await?;
            Ok(json!({ "id": id, "path": path, "moved": true }))
        }
        (None, None) => {
            actions::space_docs::place(&ctx.actor, board, id, args.space_id, args.parent_id, args.before_id).await?;
            Ok(json!({ "id": id, "space_id": args.space_id, "parent_id": args.parent_id, "moved": true }))
        }
        _ => refused("give both path and to, to rename a LaTeX document's file"),
    }
}

async fn file_history(ctx: &Ctx<'_>, args: FileArgs) -> ToolResult {
    let versions = actions::space_docs::versions(&ctx.actor, args.board_id, args.file_id).await?;
    let total = versions.len();
    let versions: Vec<Value> = versions
        .iter()
        .take(MAX_VERSIONS)
        .enumerate()
        .map(|(i, version)| {
            json!({
                "version_id": version.id,
                "title": version.title,
                "edited_by": by(&version.edited_by),
                "started_at": version.created_at,
                "last_saved_at": version.updated_at,
                "current": i == 0,
            })
        })
        .collect();
    Ok(json!({ "id": args.file_id, "versions": versions, "total": total }))
}

#[derive(Deserialize)]
struct VersionArgs {
    board_id: Uuid,
    file_id: Uuid,
    version_id: Uuid,
}

async fn read_file_version(ctx: &Ctx<'_>, args: VersionArgs) -> ToolResult {
    let (board, id) = (args.board_id, args.file_id);
    let kind = actions::space_docs::read(&ctx.actor, board, id).await?.kind;
    let (version, value, before) = actions::space_docs::at_version(&ctx.actor, board, id, args.version_id).await?;
    let content = kind.render(&value);
    let before = before.map(|before| kind.render(&before)).unwrap_or_default();
    // Only what changed: the lines kept would repeat the content.
    let changes: Vec<String> = line_diff(&before, &content)
        .into_iter()
        .filter_map(|line| match line.kind {
            DiffKind::Same => None,
            DiffKind::Added => Some(format!("+ {}", line.text)),
            DiffKind::Removed => Some(format!("- {}", line.text)),
        })
        .collect();
    Ok(json!({
        "id": id,
        "version_id": version.id,
        "title": version.title,
        "content": content,
        "changes": changes,
        "edited_by": by(&version.edited_by),
        "started_at": version.created_at,
        "last_saved_at": version.updated_at,
    }))
}

async fn restore_file_version(ctx: &Ctx<'_>, args: VersionArgs) -> ToolResult {
    let version =
        actions::space_docs::restore_version(&ctx.actor, args.board_id, args.file_id, args.version_id).await?;
    Ok(json!({ "id": args.file_id, "restored": args.version_id, "version": version }))
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use models::study::{DECK, QUIZ};

    use super::*;

    fn listed(id: u128, parent: Option<u128>, kind: &'static dyn Kind, title: &str) -> Listed {
        Listed {
            id: Uuid::from_u128(id),
            space: Uuid::nil(),
            parent: parent.map(Uuid::from_u128),
            kind,
            title: title.into(),
            updated_at: Utc::now(),
        }
    }

    #[test]
    fn folders_list_as_directories() {
        let files = [
            listed(1, None, &FOLDER, "Plans"),
            listed(2, Some(1), &FOLDER, "Old"),
            listed(3, Some(2), &PAGE, "Spec"),
            listed(4, Some(3), &PAGE, "Detail"),
            listed(5, Some(1), &DECK, "Words"),
            listed(6, Some(5), &QUIZ, "Quick"),
            listed(7, None, &FOLDER, "Plans"),
        ];
        let mut under: HashMap<(Uuid, Option<Uuid>), Vec<&Listed>> = HashMap::new();
        for file in &files {
            under.entry((file.space, file.parent)).or_default().push(file);
        }
        let mut out = Vec::new();
        list_in(&under, Uuid::nil(), None, "Notes", &mut out);
        let paths: Vec<&str> = out.iter().map(|file| file["path"].as_str().unwrap()).collect();
        assert_eq!(
            paths,
            [
                "Notes/Plans/",
                "Notes/Plans/Old/",
                "Notes/Plans/Old/Spec.smd",
                "Notes/Plans/Old/Spec/Detail.smd",
                "Notes/Plans/Words.sdek",
                "Notes/Plans/Words/Quick.squiz",
                "Notes/Plans (2)/",
            ]
        );
    }
}
