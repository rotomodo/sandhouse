//! LaTeX spaces: documents written in LaTeX together, Overleaf style, and
//! compiled to PDF by the LaTeX service (`crates/latex`).
//!
//! - `/boards/<id>/s/<space>` (`LatexSpace`, here): the space's documents,
//!   as on this device (`device_docs`), and its library of references
//!   (`refs.rs`), shared by all of them.
//! - `/boards/<id>/latex/<doc>` (`LatexDocPage`, `doc.rs`): one, with its
//!   files on the left, the open file in the editor (CodeMirror, through
//!   `bridge.js`) and the PDF on the right. Text files are edited by
//!   everyone at once, as pages are (`shared_text`).

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    doc_space::{DocMenu, NewButton, SpaceHead, create_doc, doc_menu_id, rename_doc, use_space_docs},
    folders::FolderBar,
    pages_space::when_edited,
    use_board,
};
use crate::{
    Route,
    components::{
        EmptyState, ErrorLine, Loading, Mutation, TitleField, ago,
        icon::{self, Icon},
        open_menu, use_mutation,
    },
};
use models::{
    board::Permission,
    latex::{CompileStatus, LATEX, LatexProject},
    space::Space,
    sync::DocMeta,
};

mod doc;
mod refs;

pub use doc::LatexDocPage;
use refs::RefsDialog;

/// A new document's title, until it's renamed.
const NEW_TITLE: &str = "Untitled document";

/// `/boards/<id>/s/<space>` for a LaTeX space: its documents, in `folder`
/// if one's open.
#[component]
pub fn LatexSpace(space: Space, folder: Option<Uuid>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let space_id = space.id;
    let adding = use_mutation();
    let can_edit = ctx.can_in(space_id, Permission::Edit);
    let mut library = use_signal(|| false);

    // As they are on this device; how each last compiled, from the server
    // when it can be reached.
    let docs = ctx.docs;
    let found = use_space_docs(space_id, &LATEX, folder);
    let builds = use_resource(use_reactive!(|(board, space_id)| async move {
        api::latex::list_latex_docs(board, space_id).await.ok()
    }));
    let built = move |id: Uuid| {
        builds.read().clone().flatten().and_then(|docs| docs.into_iter().find(|doc| doc.id == id)).and_then(|doc| doc.built)
    };

    // Made at once as "Untitled document", from a small article, and
    // opened; it's renamed from its title there, or from its ⋯ here.
    let add = move |_: MouseEvent| {
        let file = LatexProject::starter(NEW_TITLE);
        match create_doc(docs, board, space_id, folder, &LATEX, &file) {
            Ok(doc) => {
                navigator().push(Route::LatexDocPage { id: board, doc });
            }
            Err(err) => adding.fail(format!("Couldn't add a document: {err}")),
        }
    };

    let body = if !found.listed {
        rsx! { Loading {} }
    } else if found.empty {
        rsx! {
            EmptyState { icon: icon::LATEX, title: "No documents yet",
                action: rsx! {
                    if can_edit {
                        NewButton { label: "New document", compact: true, onclick: add }
                    }
                },
                "Write papers, theses and reports in LaTeX together: everyone types in the same files at once, "
                "and compiling shows the PDF beside them. References you add to the space's library can be cited in any of its documents."
            }
        }
    } else {
        rsx! {
            FolderBar { space: space.clone(), folder, onerror: move |err| adding.fail(err) }
            ul { class: "lx-docs",
                for doc in found.here {
                    DocRow { key: "{doc.id}", built: built(doc.id), doc, can_edit, errors: adding }
                }
            }
        }
    };

    rsx! {
        SpaceHead { space: space.clone(), errors: adding,
            actions: rsx! {
                button { class: "button button-ghost button-small wk-head-button", r#type: "button",
                    title: "References",
                    onclick: move |_| library.set(true),
                    Icon { paths: icon::BOOK, size: 14 }
                    span { class: "wk-head-label", "References" }
                }
                if can_edit {
                    NewButton { label: "New document", compact: true, onclick: add }
                }
            },
        }
        div { class: "bw-scroll",
            div { class: "lx-space",
                ErrorLine { error: adding.error(), class: "feed-note feed-error" }
                {body}
            }
        }
        if library() {
            RefsDialog { board, space: space_id, can_edit, on_close: move |_| library.set(false) }
        }
    }
}

/// One document: a link to it, with a ⋯ (`DocMenu`: rename, move, move to
/// the trash) on hovering or right-clicking it for those who can edit.
/// `built`: how it last compiled, if the server's said.
#[component]
fn DocRow(doc: DocMeta, built: Option<CompileStatus>, can_edit: bool, errors: Mutation) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let docs = ctx.docs;
    let id = doc.id;
    let mut renaming = use_signal(|| false);
    let title = doc.title.clone();
    let edited = when_edited(&ago(doc.updated_at));
    let by = doc.updated_by.and_then(|user| ctx.member_name(user));
    let files = if doc.size == 1 { "1 file".to_owned() } else { format!("{} files", doc.size) };
    let (state, state_class) = match built {
        Some(CompileStatus::Success) => ("Compiled", "lx-pill lx-pill-ok"),
        Some(CompileStatus::Failed) => ("Has errors", "lx-pill lx-pill-bad"),
        Some(CompileStatus::TooBig | CompileStatus::Invalid) => ("Didn't compile", "lx-pill lx-pill-bad"),
        None => ("Not compiled yet", "lx-pill"),
    };

    let rename = move |next: Option<String>| {
        renaming.set(false);
        if let Some(next) = next {
            rename_doc(docs, board, id, next, errors);
        }
    };

    let meta = rsx! {
        span { class: "lx-doc-meta",
            "{files} · Edited {edited}"
            if let Some(by) = by { " by {by}" }
        }
        span { class: state_class, "{state}" }
    };
    rsx! {
        li { class: "lx-doc-row",
            oncontextmenu: move |event| {
                if can_edit && !renaming() {
                    event.prevent_default();
                    open_menu(&doc_menu_id("row", id));
                }
            },
            if renaming() {
                div { class: "lx-doc",
                    Icon { paths: icon::LATEX, size: 18 }
                    TitleField { title: title.clone(), label: "Document title", max: models::latex::MAX_TITLE, class: "lx-doc-title lx-doc-rename", on_done: rename }
                    {meta}
                }
            } else {
                Link { class: "lx-doc", to: Route::LatexDocPage { id: board, doc: id },
                    Icon { paths: icon::LATEX, size: 18 }
                    span { class: "lx-doc-title", "{title}" }
                    {meta}
                }
                if can_edit {
                    span { class: "page-actions",
                        DocMenu {
                            doc: id,
                            space: doc.space,
                            parent: doc.parent,
                            title: title.clone(),
                            route: Route::LatexDocPage { id: board, doc: id },
                            place: "row",
                            menu: errors,
                            on_rename: move |_| renaming.set(true),
                            on_trashed: |_| {},
                        }
                    }
                }
            }
        }
    }
}
