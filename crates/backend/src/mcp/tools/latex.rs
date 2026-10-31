//! LaTeX spaces: documents and their files, compiling, and each space's
//! library of references. All through `actions::latex`, as the app does.
//! Writing a file replaces it whole; people editing it at the time see the
//! change merge into what they're typing (`db::latex_docs`).

use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Ctx, Tool, ToolResult, board_id, images::decode, object, refused, space_id, spaces_of, uuid};
use crate::{actions, db::latex::Contents};
use models::{
    latex::{Build, LatexDoc, MAX_UPLOAD},
    space::SpaceKind,
};

/// How much of a compile's log a tool answers with: its end, where TeX
/// stops.
const LOG_TAIL: usize = 6000;

fn doc_id() -> Value {
    uuid("The LaTeX document's id, from list_latex_docs.")
}

fn path() -> Value {
    json!({ "type": "string", "maxLength": 300, "description": "The file's path in the document, e.g. main.tex, chapters/intro.tex or figures/plot.png." })
}

pub(super) const TOOLS: &[Tool] = &[
    Tool {
        name: "list_latex_docs",
        run: handler!(list_latex_docs),
        title: "List LaTeX documents",
        description: "The documents in a LaTeX space (or in every LaTeX space on the board you can see): ids, titles, how many files each has and how its last compile went.",
        writes: false,
        destructive: false,
        schema: || {
            object(json!({ "board_id": board_id(), "space_id": space_id("Only this LaTeX space.") }), &["board_id"])
        },
    },
    Tool {
        name: "get_latex_doc",
        run: handler!(get_latex_doc),
        title: "Get a LaTeX document",
        description: "A LaTeX document: its files (paths, sizes, which are text), its main file (the one compiled) and how its last compile went, with errors and the lines they're on.",
        writes: false,
        destructive: false,
        schema: || object(json!({ "board_id": board_id(), "doc_id": doc_id() }), &["board_id", "doc_id"]),
    },
    Tool {
        name: "create_latex_doc",
        run: handler!(create_latex_doc),
        title: "Create a LaTeX document",
        description: "Adds a document to a LaTeX space, with a main.tex holding a small article to start from (which cites the space's library as references.bib). Write its files with write_latex_file.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "space_id": space_id("The LaTeX space."),
                    "title": { "type": "string", "maxLength": 120, "description": "What it's called on the board." },
                }),
                &["board_id", "space_id", "title"],
            )
        },
    },
    Tool {
        name: "read_latex_file",
        run: handler!(read_latex_file),
        title: "Read a LaTeX file",
        description: "What's in one of a document's files: the text of a source file (.tex, .bib, .sty, …); for a picture or other binary file, its size and an address to fetch it from.",
        writes: false,
        destructive: false,
        schema: || {
            object(
                json!({ "board_id": board_id(), "doc_id": doc_id(), "path": path() }),
                &["board_id", "doc_id", "path"],
            )
        },
    },
    Tool {
        name: "write_latex_file",
        run: handler!(write_latex_file),
        title: "Write a LaTeX file",
        description: "Writes one of a document's files whole, making it (and its folders) if it isn't there: give `text` for a source file, or `data` (base64) for a picture, PDF figure or font. \
Anyone editing the file at the time sees your version merge into theirs. Read it first (read_latex_file) to change part of it. Compile with compile_latex_doc to check it.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "doc_id": doc_id(),
                    "path": path(),
                    "text": { "type": "string", "description": "The whole file, for a text file." },
                    "data": { "type": "string", "description": "The file's bytes as standard base64 (or a data: URL), for a binary file. Up to 20 MB." },
                }),
                &["board_id", "doc_id", "path"],
            )
        },
    },
    Tool {
        name: "move_latex_file",
        run: handler!(move_latex_file),
        title: "Move or rename a LaTeX file",
        description: "Moves (renames) one of a document's files. If it's the main file, the new path becomes the main file.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({ "board_id": board_id(), "doc_id": doc_id(), "from": path(), "to": path() }),
                &["board_id", "doc_id", "from", "to"],
            )
        },
    },
    Tool {
        name: "delete_latex_file",
        run: handler!(delete_latex_file),
        title: "Delete a LaTeX file",
        description: "Deletes one of a document's files for good. Not the main file.",
        writes: true,
        destructive: true,
        schema: || {
            object(
                json!({ "board_id": board_id(), "doc_id": doc_id(), "path": path() }),
                &["board_id", "doc_id", "path"],
            )
        },
    },
    Tool {
        name: "compile_latex_doc",
        run: handler!(compile_latex_doc),
        title: "Compile a LaTeX document",
        description: "Compiles a document to PDF as it is now (its main file, with BibTeX and as many runs as it takes), and answers how it went: errors and warnings with their files and lines, the end of the log, and where the PDF is. \
Everyone with the document open sees the new PDF.",
        writes: true,
        destructive: false,
        schema: || object(json!({ "board_id": board_id(), "doc_id": doc_id() }), &["board_id", "doc_id"]),
    },
    Tool {
        name: "list_references",
        run: handler!(list_references),
        title: "List a LaTeX space's references",
        description: "A LaTeX space's library of references: each one's citation key (for \\cite{key}), title, authors, year and DOI. Documents in the space get them as references.bib when compiled.",
        writes: false,
        destructive: false,
        schema: || {
            object(
                json!({ "board_id": board_id(), "space_id": space_id("The LaTeX space.") }),
                &["board_id", "space_id"],
            )
        },
    },
    Tool {
        name: "find_references",
        run: handler!(find_references),
        title: "Find references to add",
        description: "Looks up a reference by DOI or arXiv id (bare, or in a link), or else searches published works by title or words. Answers each with its BibTeX; add the ones wanted with add_references.",
        writes: false,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "space_id": space_id("The LaTeX space it's for."),
                    "query": { "type": "string", "maxLength": 300, "description": "A DOI, an arXiv id, or words from the title." },
                }),
                &["board_id", "space_id", "query"],
            )
        },
    },
    Tool {
        name: "add_references",
        run: handler!(add_references),
        title: "Add references",
        description: "Adds BibTeX entries (one or several; from find_references, or written out) to a LaTeX space's library. A key the library has already gets a letter after it, unless `replace` is true. Answers the keys as added.",
        writes: true,
        destructive: false,
        schema: || {
            object(
                json!({
                    "board_id": board_id(),
                    "space_id": space_id("The LaTeX space."),
                    "bibtex": { "type": "string", "description": "One or more BibTeX entries." },
                    "replace": { "type": "boolean", "description": "Replace entries with the same keys rather than keeping both. Default false." },
                }),
                &["board_id", "space_id", "bibtex"],
            )
        },
    },
    Tool {
        name: "remove_reference",
        run: handler!(remove_reference),
        title: "Remove a reference",
        description: "Takes a reference out of a LaTeX space's library, by its id from list_references.",
        writes: true,
        destructive: true,
        schema: || {
            object(
                json!({ "board_id": board_id(), "space_id": space_id("The LaTeX space."), "reference_id": uuid("The reference's id.") }),
                &["board_id", "space_id", "reference_id"],
            )
        },
    },
    Tool {
        name: "trash_latex_doc",
        run: handler!(trash_latex_doc),
        title: "Trash a LaTeX document",
        description: "Moves a LaTeX document to the board's trash, from where it can be put back for a while.",
        writes: true,
        destructive: true,
        schema: || object(json!({ "board_id": board_id(), "doc_id": doc_id() }), &["board_id", "doc_id"]),
    },
];

fn doc_url(ctx: &Ctx<'_>, board: Uuid, doc: &LatexDoc) -> String {
    ctx.url(format!("/boards/{board}/latex/{}", doc.id))
}

fn pdf_url(ctx: &Ctx<'_>, board: Uuid, doc: Uuid) -> String {
    ctx.url(format!("/api/boards/{board}/latex/{doc}/pdf"))
}

fn build_json(ctx: &Ctx<'_>, board: Uuid, doc: Uuid, build: &Build) -> Value {
    let log = &build.log;
    let mut start = log.len().saturating_sub(LOG_TAIL);
    while !log.is_char_boundary(start) {
        start += 1;
    }
    json!({
        "status": build.status,
        "errors_and_warnings": build.diagnostics,
        "log_tail": &log[start..],
        "took_ms": build.took_ms,
        "built_at": build.built_at,
        "pdf_url": build.has_pdf.then(|| pdf_url(ctx, board, doc)),
    })
}

#[derive(Deserialize)]
struct ListDocs {
    board_id: Uuid,
    space_id: Option<Uuid>,
}

async fn list_latex_docs(ctx: &Ctx<'_>, args: ListDocs) -> ToolResult {
    let mut docs = Vec::new();
    for space in spaces_of(ctx, args.board_id, args.space_id, SpaceKind::Latex).await? {
        for doc in actions::latex::list(&ctx.actor, args.board_id, space).await? {
            docs.push(json!({
                "id": doc.id,
                "space_id": doc.space_id,
                "title": doc.title,
                "files": doc.files,
                "last_compile": doc.built,
                "updated_at": doc.updated_at,
            }));
        }
    }
    Ok(json!({ "docs": docs }))
}

#[derive(Deserialize)]
struct DocArgs {
    board_id: Uuid,
    doc_id: Uuid,
}

async fn get_latex_doc(ctx: &Ctx<'_>, args: DocArgs) -> ToolResult {
    let doc = actions::latex::get(&ctx.actor, args.board_id, args.doc_id).await?;
    Ok(doc_json(ctx, args.board_id, &doc))
}

fn doc_json(ctx: &Ctx<'_>, board: Uuid, doc: &LatexDoc) -> Value {
    json!({
        "id": doc.id,
        "space_id": doc.space_id,
        "title": doc.title,
        "main_file": doc.main_file,
        "files": doc.files.iter().map(|file| json!({ "path": file.path, "text": file.text, "bytes": file.size })).collect::<Vec<_>>(),
        "last_compile": doc.build.as_ref().map(|build| build_json(ctx, board, doc.id, build)),
        "in_trash": doc.trashed_at.is_some(),
        "url": doc_url(ctx, board, doc),
    })
}

#[derive(Deserialize)]
struct CreateDoc {
    board_id: Uuid,
    space_id: Uuid,
    title: String,
}

async fn create_latex_doc(ctx: &Ctx<'_>, args: CreateDoc) -> ToolResult {
    let doc = actions::latex::create(&ctx.actor, args.board_id, args.space_id, &args.title).await?;
    Ok(doc_json(ctx, args.board_id, &doc))
}

#[derive(Deserialize)]
struct FileArgs {
    board_id: Uuid,
    doc_id: Uuid,
    path: String,
}

async fn read_latex_file(ctx: &Ctx<'_>, args: FileArgs) -> ToolResult {
    Ok(match actions::latex::read_file(&ctx.actor, args.board_id, args.doc_id, &args.path).await? {
        Contents::Text(text) => json!({ "path": args.path, "text": text }),
        Contents::Bytes(bytes) => json!({
            "path": args.path,
            "binary": true,
            "bytes": bytes.len(),
            "url": ctx.url(format!(
                "/api/boards/{}/latex/{}/raw?path={}",
                args.board_id,
                args.doc_id,
                url::form_urlencoded::byte_serialize(args.path.as_bytes()).collect::<String>()
            )),
        }),
    })
}

#[derive(Deserialize)]
struct WriteFile {
    board_id: Uuid,
    doc_id: Uuid,
    path: String,
    text: Option<String>,
    data: Option<String>,
}

async fn write_latex_file(ctx: &Ctx<'_>, args: WriteFile) -> ToolResult {
    let bytes = match (args.text, args.data) {
        (Some(text), None) => text.into_bytes(),
        (None, Some(data)) => match decode(&data, MAX_UPLOAD) {
            Ok(bytes) => bytes,
            Err(why) => return refused(why),
        },
        _ => return refused("give exactly one of text (a source file) or data (base64, a binary file)"),
    };
    let path = actions::latex::write_file(&ctx.actor, args.board_id, args.doc_id, &args.path, bytes).await?;
    Ok(json!({ "path": path, "written": true }))
}

#[derive(Deserialize)]
struct MoveFile {
    board_id: Uuid,
    doc_id: Uuid,
    from: String,
    to: String,
}

async fn move_latex_file(ctx: &Ctx<'_>, args: MoveFile) -> ToolResult {
    let path = actions::latex::rename_file(&ctx.actor, args.board_id, args.doc_id, &args.from, &args.to).await?;
    Ok(json!({ "path": path, "moved": true }))
}

async fn delete_latex_file(ctx: &Ctx<'_>, args: FileArgs) -> ToolResult {
    actions::latex::delete_file(&ctx.actor, args.board_id, args.doc_id, &args.path).await?;
    Ok(json!({ "deleted": true }))
}

async fn compile_latex_doc(ctx: &Ctx<'_>, args: DocArgs) -> ToolResult {
    let build = actions::latex::compile(&ctx.actor, args.board_id, args.doc_id).await?;
    Ok(build_json(ctx, args.board_id, args.doc_id, &build))
}

#[derive(Deserialize)]
struct SpaceArgs {
    board_id: Uuid,
    space_id: Uuid,
}

async fn list_references(ctx: &Ctx<'_>, args: SpaceArgs) -> ToolResult {
    let refs = actions::latex::refs(&ctx.actor, args.board_id, args.space_id).await?;
    Ok(json!({ "references": refs }))
}

#[derive(Deserialize)]
struct FindRefs {
    board_id: Uuid,
    space_id: Uuid,
    query: String,
}

async fn find_references(ctx: &Ctx<'_>, args: FindRefs) -> ToolResult {
    let found = actions::latex::find_refs(&ctx.actor, args.board_id, args.space_id, &args.query).await?;
    Ok(json!({ "found": found }))
}

#[derive(Deserialize)]
struct AddRefs {
    board_id: Uuid,
    space_id: Uuid,
    bibtex: String,
    #[serde(default)]
    replace: bool,
}

async fn add_references(ctx: &Ctx<'_>, args: AddRefs) -> ToolResult {
    let added = actions::latex::add_refs(&ctx.actor, args.board_id, args.space_id, &args.bibtex, args.replace).await?;
    Ok(
        json!({ "added": added.iter().map(|it| json!({ "id": it.id, "key": it.key, "title": it.title })).collect::<Vec<_>>() }),
    )
}

#[derive(Deserialize)]
struct RemoveRef {
    board_id: Uuid,
    space_id: Uuid,
    reference_id: Uuid,
}

async fn remove_reference(ctx: &Ctx<'_>, args: RemoveRef) -> ToolResult {
    actions::latex::remove_ref(&ctx.actor, args.board_id, args.space_id, args.reference_id).await?;
    Ok(json!({ "removed": true }))
}

async fn trash_latex_doc(ctx: &Ctx<'_>, args: DocArgs) -> ToolResult {
    actions::latex::trash(&ctx.actor, args.board_id, args.doc_id).await?;
    Ok(json!({ "trashed": true }))
}
