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
    PaneHeader,
    folders::{self, FolderBar, MoveTo},
    pages_space::when_edited,
    space::SpaceIcon,
    space_dialog::SpaceActions,
    use_board,
};
use crate::{
    Route,
    components::{
        Dropdown, DropdownAction, DropdownNewTab, DropdownSeparator, EmptyState, ErrorLine, Loading, Mutation,
        TitleField, ago,
        icon::{self, Icon},
        open_menu, use_mutation,
    },
};
use models::{
    board::Permission,
    latex::{CompileStatus, LATEX, LatexProject},
    space::Space,
    space_doc::Kind,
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
    let can_delete = ctx.can_in(space_id, Permission::Delete);
    let board_name = ctx.board.read().name.clone();
    let mut library = use_signal(|| false);

    // As they are on this device; how each last compiled, from the server
    // when it can be reached.
    let docs = ctx.docs;
    let listed = docs.listed(board);
    let mut all: Vec<DocMeta> = docs
        .metas(board)
        .into_iter()
        .filter(|meta| meta.space == space_id && meta.kind == LATEX.name() && meta.trashed_at.is_none())
        .collect();
    all.sort_by_key(|meta| meta.position);
    let any = !all.is_empty();
    all.retain(|meta| meta.parent == folder);
    let builds = use_resource(use_reactive!(|(board, space_id)| async move {
        api::latex::list_latex_docs(board, space_id).await.ok()
    }));
    let built = move |id: Uuid| {
        builds.read().clone().flatten().and_then(|docs| docs.into_iter().find(|doc| doc.id == id)).and_then(|doc| doc.built)
    };

    // Made at once as "Untitled document", from a small article, and
    // opened; it's renamed from its title there, or from its ⋯ here.
    let add = move |_| {
        let made = serde_json::to_value(LatexProject::starter(NEW_TITLE))
            .map_err(|err| err.to_string())
            .and_then(|value| docs.create(board, space_id, folder, &LATEX, &value));
        match made {
            Ok(doc) => {
                navigator().push(Route::LatexDocPage { id: board, doc });
            }
            Err(err) => adding.fail(format!("Couldn't add a document: {err}")),
        }
    };
    let bare = folder.is_none() && folders::folders_in(ctx, space_id).is_empty();

    // Just the + in a phone's header (`wk-head-label`).
    let new_button = rsx! {
        button { class: "button button-primary button-small wk-head-button", r#type: "button",
            title: "New document",
            onclick: add,
            Icon { paths: icon::PLUS, size: 14 }
            span { class: "wk-head-label", "New document" }
        }
    };

    let body = if !listed {
        rsx! { Loading {} }
    } else if !any && bare {
        rsx! {
            EmptyState { icon: icon::LATEX, title: "No documents yet",
                action: rsx! { if can_edit { {new_button.clone()} } },
                "Write papers, theses and reports in LaTeX together: everyone types in the same files at once, "
                "and compiling shows the PDF beside them. References you add to the space's library can be cited in any of its documents."
            }
        }
    } else {
        rsx! {
            FolderBar { space: space.clone(), folder, onerror: move |err| adding.fail(err) }
            ul { class: "lx-docs",
                for doc in all {
                    DocRow { key: "{doc.id}", built: built(doc.id), doc, can_edit, can_delete, errors: adding }
                }
            }
        }
    };

    rsx! {
        document::Title { "{space.title} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                SpaceActions { space: space.clone(), place: "head", onerror: move |err| adding.fail(err) }
                button { class: "button button-ghost button-small wk-head-button", r#type: "button",
                    title: "References",
                    onclick: move |_| library.set(true),
                    Icon { paths: icon::BOOK, size: 14 }
                    span { class: "wk-head-label", "References" }
                }
                if can_edit { {new_button} }
            },
            SpaceIcon { kind: space.kind, emoji: space.emoji.clone(), size: 16 }
            span { "{space.title}" }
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

/// One document: a link to it, with a ⋯ (rename, copy link, move to the
/// trash) on hovering or right-clicking it for those who can edit.
/// `built`: how it last compiled, if the server's said.
#[component]
fn DocRow(doc: DocMeta, built: Option<CompileStatus>, can_edit: bool, can_delete: bool, errors: Mutation) -> Element {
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
        let Some(next) = next else { return };
        if let Err(err) = docs.change::<LatexProject, _>(board, id, |project| project.title = next) {
            errors.fail(format!("Couldn't rename it: {err}"));
        }
    };
    let on_trash = move |_| docs.trash(board, id, true);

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
                    open_menu(&format!("latex-row-{id}"));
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
                        Dropdown {
                            id: format!("latex-row-{id}"),
                            class: "page-action",
                            label: format!("Rename and more: {title}"),
                            align_end: true,
                            trigger: rsx! { Icon { paths: icon::DOTS, size: 16 } },
                            DropdownNewTab { to: Route::LatexDocPage { id: board, doc: id } }
                            DropdownSeparator {}
                            DropdownAction { onclick: move |_| renaming.set(true),
                                Icon { paths: icon::PENCIL, size: 16 }
                                span { class: "dropdown-item-text", "Rename" }
                            }
                            MoveTo { space: doc.space, doc: id, parent: doc.parent, on_moved: |_| {} }
                            if can_delete {
                                DropdownSeparator {}
                                DropdownAction { danger: true, onclick: on_trash,
                                    Icon { paths: icon::TRASH, size: 16 }
                                    span { class: "dropdown-item-text", "Move to trash" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
