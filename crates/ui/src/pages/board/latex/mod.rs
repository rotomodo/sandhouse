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

use super::{PaneHeader, pages_space::when_edited, space::SpaceIcon, space_dialog::SpaceActions, use_board};
use crate::{
    Route,
    components::{
        EmptyState, ErrorLine, LoadError, Loading, ago,
        icon::{self, Icon},
        use_mutation,
    },
    error_text,
    gateway::use_topic,
};
use models::{
    board::Permission,
    gateway::Topic,
    latex::{CompileStatus, LatexDocSummary, MAX_TITLE},
    space::Space,
};

mod doc;
mod refs;

pub use doc::LatexDocPage;
use refs::RefsDialog;

/// `/boards/<id>/s/<space>` for a LaTeX space: its documents.
#[component]
pub fn LatexSpace(space: Space) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let space_id = space.id;
    let adding = use_mutation();
    let can_edit = ctx.can_in(space_id, Permission::Edit);
    let board_name = ctx.board.read().name.clone();
    let mut naming = use_signal(|| false);
    let mut draft = use_signal(String::new);
    let mut library = use_signal(|| false);

    let mut loaded = use_resource(use_reactive!(|(board, space_id)| async move {
        api::latex::list_latex_docs(board, space_id).await.map_err(|err| error_text(&err))
    }));
    // A document added, renamed or trashed, here or elsewhere.
    let news = use_topic(Topic::Space(space_id));
    use_future(move || async move {
        loop {
            news.changed(15_000).await;
            loaded.restart();
        }
    });

    let add = move || {
        let title = draft.peek().trim().to_owned();
        let title = if title.is_empty() { "Untitled document".to_owned() } else { title };
        adding.run_as("add a document", api::latex::create_latex_doc(board, space_id, title), move |doc| {
            naming.set(false);
            draft.set(String::new());
            navigator().push(Route::LatexDocPage { id: board, doc: doc.id });
        });
    };

    let new_button = rsx! {
        button { class: "button button-primary button-small", r#type: "button", disabled: adding.busy(),
            onclick: move |_| naming.set(true),
            Icon { paths: icon::PLUS, size: 14 }
            "New document"
        }
    };

    let body = match &*loaded.read() {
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
                    DocRow { key: "{doc.id}", doc }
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
                if naming() {
                    form { class: "lx-new",
                        onsubmit: move |event: FormEvent| {
                            event.prevent_default();
                            add();
                        },
                        input {
                            r#type: "text",
                            value: "{draft}",
                            placeholder: "What's it called?",
                            "aria-label": "New document's title",
                            maxlength: MAX_TITLE as i64,
                            disabled: adding.busy(),
                            oninput: move |event| draft.set(event.value()),
                            onkeydown: move |event| {
                                if event.key() == Key::Escape {
                                    naming.set(false);
                                }
                            },
                            onmounted: move |event| async move {
                                let _ = event.set_focus(true).await;
                            },
                        }
                        button { class: "button button-primary button-small", r#type: "submit", disabled: adding.busy(), "Create" }
                        button { class: "button button-ghost button-small", r#type: "button", onclick: move |_| naming.set(false), "Cancel" }
                    }
                }
                ErrorLine { error: adding.error(), class: "feed-note feed-error" }
                {body}
            }
        }
        if library() {
            RefsDialog { board, space: space_id, can_edit, on_close: move |_| library.set(false) }
        }
    }
}

#[component]
fn DocRow(doc: LatexDocSummary) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let edited = when_edited(&ago(doc.updated_at));
    let by = doc.updated_by.as_ref().map(|user| user.display_name());
    let files = if doc.files == 1 { "1 file".to_owned() } else { format!("{} files", doc.files) };
    let (state, state_class) = match doc.built {
        Some(CompileStatus::Success) => ("Compiled", "lx-pill lx-pill-ok"),
        Some(CompileStatus::Failed) => ("Has errors", "lx-pill lx-pill-bad"),
        Some(CompileStatus::TooBig | CompileStatus::Invalid) => ("Didn't compile", "lx-pill lx-pill-bad"),
        None => ("Not compiled yet", "lx-pill"),
    };
    rsx! {
        li {
            Link { class: "lx-doc", to: Route::LatexDocPage { id: board, doc: doc.id },
                Icon { paths: icon::LATEX, size: 18 }
                span { class: "lx-doc-title", "{doc.title}" }
                span { class: "lx-doc-meta",
                    "{files} · Edited {edited}"
                    if let Some(by) = by { " by {by}" }
                }
                span { class: state_class, "{state}" }
            }
        }
    }
}
