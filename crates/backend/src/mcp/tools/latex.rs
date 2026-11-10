//! LaTeX spaces: compiling a document, and each space's library of
//! references. All through `actions::latex`, as the app does. The
//! documents themselves (`.stex`) and the files in them are read and
//! written with the file tools (`files.rs`, with a `path`).

use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Ctx, Tool, ToolResult, board_id, object, space_id, uuid};
use crate::actions;
use models::latex::Build;

/// How much of a compile's log a tool answers with: its end, where TeX
/// stops.
const LOG_TAIL: usize = 6000;

fn doc_id() -> Value {
    uuid("The LaTeX document's id: its .stex file's, from list_files.")
}

pub(super) const TOOLS: &[Tool] = &[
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
];

fn pdf_url(ctx: &Ctx<'_>, board: Uuid, doc: Uuid) -> String {
    ctx.url(format!("/api/boards/{board}/latex/{doc}/pdf"))
}

pub(super) fn build_json(ctx: &Ctx<'_>, board: Uuid, doc: Uuid, build: &Build) -> Value {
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
struct DocArgs {
    board_id: Uuid,
    doc_id: Uuid,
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
