//! LaTeX spaces: documents written in LaTeX together, Overleaf style, and
//! compiled to PDF by the LaTeX service (`crates/latex`).
//!
//! - `/boards/<id>/s/<space>` (`LatexSpace`, here): the space's documents,
//!   and its library of references (`refs.rs`), shared by all of them.
//! - `/boards/<id>/latex/<doc>` (`LatexDocPage`, `doc.rs`): one, with its
//!   files on the left, the open file in the editor (CodeMirror, through
//!   `bridge.js`) and the PDF on the right. Text files are edited by
//!   everyone at once, as pages are (`page_sync::DocSync`).

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    PaneHeader, pages_space::when_edited, refresh::use_refreshed, space::SpaceIcon, space_dialog::SpaceActions, use_board,
};
use crate::{
    Route,
    cache::{Key, use_cached},
    components::{
        Dropdown, DropdownAction, DropdownSeparator, EmptyState, ErrorLine, LoadError, Loading, Mutation, ago,
        icon::{self, Icon},
        open_menu, use_mutation,
    },
    copy_link, error_text,
    gateway::use_topic,
    sleep,
};
use models::{
    board::Permission,
    gateway::Topic,
    latex::{CompileStatus, LatexDocSummary},
    space::Space,
};

mod doc;
mod refs;

pub use doc::LatexDocPage;
use doc::TitleField;
use refs::RefsDialog;

/// How long a row's ⋯ shows a tick after Copy link, in milliseconds.
const COPIED_MS: u32 = 1_500;

/// `/boards/<id>/s/<space>` for a LaTeX space: its documents.
#[component]
pub fn LatexSpace(space: Space) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let space_id = space.id;
    let adding = use_mutation();
    let can_edit = ctx.can_in(space_id, Permission::Edit);
    let can_delete = ctx.can_in(space_id, Permission::Delete);
    let board_name = ctx.board.read().name.clone();
    let mut library = use_signal(|| false);

    // Seen before: shown at once, from the cache, and fetched again in the
    // background (`use_refreshed`), here and when anything changes it.
    let loaded = use_cached((board, space_id), |(_, space)| Key::LatexSpace(*space), |_| true, load_docs)?;
    let loaded = use_refreshed(&loaded, (board, space_id), |_| false, load_docs);
    let refresh = loaded.refresh;
    // A document added, renamed or trashed, here or elsewhere.
    let news = use_topic(Topic::Space(space_id));
    use_future(move || async move {
        loop {
            news.changed(15_000).await;
            refresh.refetch();
        }
    });

    // Made at once as "Untitled document" (named by the server) and opened;
    // it's renamed from its title there, or from its ⋯ here.
    let add = move |_| {
        adding.run_as("add a document", api::latex::create_latex_doc(board, space_id, String::new()), move |doc| {
            navigator().push(Route::LatexDocPage { id: board, doc: doc.id });
        });
    };

    let new_button = rsx! {
        button { class: "button button-primary button-small", r#type: "button", disabled: adding.busy(),
            onclick: add,
            Icon { paths: icon::PLUS, size: 14 }
            "New document"
        }
    };

    let body = match &loaded.result {
        None => rsx! { Loading {} },
        Some(Err(err)) => rsx! { LoadError { what: "open this space", err } },
        Some(Ok(docs)) if docs.is_empty() => rsx! {
            EmptyState { icon: icon::LATEX, title: "No documents yet",
                action: rsx! { if can_edit { {new_button.clone()} } },
                "Write papers, theses and reports in LaTeX together: everyone types in the same files at once, "
                "and compiling shows the PDF beside them. References you add to the space's library can be cited in any of its documents."
            }
        },
        Some(Ok(docs)) => rsx! {
            ul { class: "lx-docs",
                for doc in docs.clone() {
                    DocRow { key: "{doc.id}", doc, can_edit, can_delete, errors: adding,
                        on_change: move |_| refresh.refetch(),
                    }
                }
            }
        },
    };

    rsx! {
        document::Title { "{space.title} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                SpaceActions { space: space.clone(), place: "head", onerror: move |err| adding.fail(err) }
                button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| library.set(true),
                    Icon { paths: icon::BOOK, size: 14 }
                    "References"
                }
                if can_edit { {new_button} }
            },
            SpaceIcon { space: space.clone(), size: 16 }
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

async fn load_docs((board, space): (Uuid, Uuid)) -> Result<Vec<LatexDocSummary>, String> {
    api::latex::list_latex_docs(board, space).await.map_err(|err| error_text(&err))
}

/// One document: a link to it, with a ⋯ (rename, copy link, move to the
/// trash) on hovering or right-clicking it for those who can edit. A new title shows at once,
/// until the list has it or the save fails.
#[component]
fn DocRow(
    doc: LatexDocSummary,
    can_edit: bool,
    can_delete: bool,
    errors: Mutation,
    on_change: EventHandler<()>,
) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let id = doc.id;
    let mut renaming = use_signal(|| false);
    let mut copied = use_signal(|| false);
    // (the title it had, the one typed), while the list still has the first.
    let mut renamed = use_signal(|| None::<(String, String)>);
    let title = match &*renamed.read() {
        Some((before, next)) if *before == doc.title => next.clone(),
        _ => doc.title.clone(),
    };
    let edited = when_edited(&ago(doc.updated_at));
    let by = doc.updated_by.as_ref().map(|user| user.display_name());
    let files = if doc.files == 1 { "1 file".to_owned() } else { format!("{} files", doc.files) };
    let (state, state_class) = match doc.built {
        Some(CompileStatus::Success) => ("Compiled", "lx-pill lx-pill-ok"),
        Some(CompileStatus::Failed) => ("Has errors", "lx-pill lx-pill-bad"),
        Some(CompileStatus::TooBig | CompileStatus::Invalid) => ("Didn't compile", "lx-pill lx-pill-bad"),
        None => ("Not compiled yet", "lx-pill"),
    };

    let rename = move |next: Option<String>| {
        renaming.set(false);
        let Some(next) = next else { return };
        let before = doc.title.clone();
        renamed.set(Some((before, next.clone())));
        spawn(async move {
            match api::latex::rename_latex_doc(board, id, next).await {
                Ok(()) => on_change.call(()),
                Err(err) => {
                    renamed.set(None);
                    errors.fail(format!("Couldn't rename it: {}", error_text(&err)));
                }
            }
        });
    };
    let on_copy = move |_| {
        spawn(async move {
            if copy_link(&Route::LatexDocPage { id: board, doc: id }).await {
                copied.set(true);
                sleep(COPIED_MS).await;
                copied.set(false);
            } else {
                errors.fail("Couldn't copy the link; copy it from the address bar instead");
            }
        });
    };
    let on_trash = move |_| {
        spawn(async move {
            match api::latex::trash_latex_doc(board, id).await {
                Ok(()) => on_change.call(()),
                Err(err) => errors.fail(format!("Couldn't move it to the trash: {}", error_text(&err))),
            }
        });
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
                    open_menu(&format!("latex-row-{id}"));
                }
            },
            if renaming() {
                div { class: "lx-doc",
                    Icon { paths: icon::LATEX, size: 18 }
                    TitleField { title: title.clone(), class: "lx-doc-title lx-doc-rename", on_done: rename }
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
                            class: if copied() { "page-action page-action-done" } else { "page-action" },
                            label: if copied() { "Link copied".to_owned() } else { format!("Rename and more: {title}") },
                            align_end: true,
                            trigger: rsx! { Icon { paths: if copied() { icon::CHECK } else { icon::DOTS }, size: 16 } },
                            DropdownAction { onclick: move |_| renaming.set(true),
                                Icon { paths: icon::PENCIL, size: 16 }
                                span { class: "dropdown-item-text", "Rename" }
                            }
                            DropdownAction { onclick: on_copy,
                                Icon { paths: icon::LINK, size: 16 }
                                span { class: "dropdown-item-text", "Copy link" }
                            }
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
