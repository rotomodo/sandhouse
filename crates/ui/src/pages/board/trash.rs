//! `/boards/<id>/trash`: the board's spaces, folders, pages, decks, quizzes, diagrams, presentations, LaTeX
//! documents and work items
//! in the trash, to put back or delete for good (editors and up; everyone
//! else just sees them), and what a page in the trash shows when it's
//! opened (`TrashedView`), read-only. Spaces go there from their ⋯ menu
//! (`space_dialog.rs`), folders from theirs (`folders.rs`), pages from theirs (`page_actions.rs`) or their own
//! page, decks and quizzes from their ⋯ (`study/`), diagrams from theirs
//! (`diagram/mod.rs`), LaTeX documents from theirs (`latex/doc.rs`), work items from
//! theirs (`work_item.rs`), and spaces, pages and work items by being
//! dragged onto the side panel's Trash. A space takes everything in it
//! along, so what's in a trashed space isn't listed on its own.
//!
//! Every kind is listed by the same `TrashRow`. Another kind that can go in
//! the trash takes a `TrashTarget` arm (putting it back, deleting it), a
//! `TrashEntry` constructor (how its row looks) and a `Trashed` field (its
//! fetch, and its heading in `sections`).

use std::future::Future;

use chrono::{DateTime, Utc};
use dioxus::prelude::*;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    BoardCtx, PaneHeader, page::SpaceCrumb, pages_space::when_edited, space::SpaceIcon, use_board,
    work_items::StateIcon,
};
use crate::{
    Route,
    cache::use_reloaded,
    components::{
        ConfirmAction, EmptyState, ErrorLine, LoadError, Loading, Markdown, Mutation, PageIcon, TrashedBanner, ago,
        icon::{self, Icon},
        use_mutation,
    },
    error_text,
};
use models::{
    board::Permission,
    diagram::TrashedDiagram,
    folder::TrashedFolder,
    latex::TrashedLatexDoc,
    page::{PageFile, TrashedPage, display_title},
    slides::TrashedPresentation,
    space::{Space, TrashedSpace},
    study::{TrashedDeck, TrashedQuiz},
    sync::DocMeta,
    user::PublicUser,
    work_item::TrashedWorkItem,
};

#[component]
pub fn Trash(id: Uuid) -> Element {
    let ctx = use_board();
    // Refetched when something's dropped on the side panel's Trash.
    let thrown = (ctx.trashed)();
    // `None` while it loads again: the list is swapped for `Loading`.
    let loaded = use_reloaded(use_reactive!(|id, thrown| async move {
        let _ = thrown;
        Trashed::fetch(id).await.map_err(|err| error_text(&err))
    }))?;
    // Any row's failure, atop the list.
    let error = use_signal(|| None::<String>);
    let board_name = ctx.board.read().name.clone();

    let body = match &loaded.and_then(|loaded| loaded.read().clone()) {
        None => rsx! { Loading {} },
        Some(Err(err)) => rsx! { LoadError { what: "open the trash", err: err.clone() } },
        Some(Ok(trashed)) => {
            let sections = trashed.sections(ctx);
            if sections.iter().all(|(_, entries)| entries.is_empty()) {
                let kinds = kinds_line(sections.iter().map(|(heading, _)| *heading));
                rsx! {
                    EmptyState { icon: icon::TRASH, title: "The trash is empty",
                        "{kinds} moved to the trash wait here until they're put back or deleted for good. "
                        span { class: "for-mouse", "Drag one onto Trash in the side panel to move it here." }
                    }
                }
            } else {
                rsx! {
                    for (heading, entries) in sections.into_iter().filter(|(_, entries)| !entries.is_empty()) {
                        h2 { class: "wk-trash-head", "{heading}" }
                        ul { class: "wk-list", "aria-label": "{heading} in the trash",
                            for entry in entries {
                                TrashRow { key: "{entry.target.key()}", entry, error, on_change: move |_| if let Some(mut loaded) = loaded { loaded.restart() } }
                            }
                        }
                    }
                }
            }
        }
    };

    rsx! {
        document::Title { "Trash · {board_name} · SandHouse" }
        PaneHeader {
            span { class: "wk-crumb wk-crumb-here", "aria-current": "page",
                Icon { paths: icon::TRASH, size: 16 }
                span { class: "wk-crumb-label", "Trash" }
            }
        }
        div { class: "bw-scroll",
            ErrorLine { error: error(), class: "form-error wk-list-error" }
            {body}
        }
    }
}

/// Everything in the trash, by kind, as the page loads it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Trashed {
    spaces: Vec<TrashedSpace>,
    folders: Vec<TrashedFolder>,
    pages: Vec<TrashedPage>,
    decks: Vec<TrashedDeck>,
    quizzes: Vec<TrashedQuiz>,
    diagrams: Vec<TrashedDiagram>,
    presentations: Vec<TrashedPresentation>,
    latex: Vec<TrashedLatexDoc>,
    items: Vec<TrashedWorkItem>,
}

impl Trashed {
    async fn fetch(board: Uuid) -> Result<Self, HttpError> {
        Ok(Self {
            spaces: api::spaces::trashed_spaces(board).await?,
            folders: api::space_docs::trashed_folders(board).await?,
            pages: api::pages::trashed_pages(board).await?,
            decks: api::study::trashed_decks(board).await?,
            quizzes: api::study::trashed_quizzes(board).await?,
            diagrams: api::diagrams::trashed_diagrams(board).await?,
            presentations: api::slides::trashed_presentations(board).await?,
            latex: api::latex::trashed_latex_docs(board).await?,
            items: api::work_items::trashed_work_items(board).await?,
        })
    }

    /// Each kind's heading and rows, in the order the page lists them
    /// (empty ones too: the empty trash names them all).
    fn sections(&self, ctx: BoardCtx) -> Vec<(&'static str, Vec<TrashEntry>)> {
        fn rows<T>(all: &[T], entry: impl Fn(&T) -> TrashEntry) -> Vec<TrashEntry> {
            all.iter().map(entry).collect()
        }
        vec![
            ("Spaces", rows(&self.spaces, |space| TrashEntry::space(space, ctx))),
            ("Folders", rows(&self.folders, |folder| TrashEntry::folder(folder, ctx))),
            ("Pages", rows(&self.pages, |page| TrashEntry::page(page, ctx))),
            ("Decks", rows(&self.decks, |deck| TrashEntry::deck(deck, ctx))),
            ("Quizzes", rows(&self.quizzes, |quiz| TrashEntry::quiz(quiz, ctx))),
            ("Diagrams", rows(&self.diagrams, |diagram| TrashEntry::diagram(diagram, ctx))),
            ("Presentations", rows(&self.presentations, |presentation| TrashEntry::presentation(presentation, ctx))),
            ("LaTeX documents", rows(&self.latex, |doc| TrashEntry::latex(doc, ctx))),
            ("Work items", rows(&self.items, |item| TrashEntry::item(item, ctx))),
        ]
    }
}

/// Something in the trash, to put back or delete for good.
#[derive(Clone, Copy, Debug, PartialEq)]
enum TrashTarget {
    Space(Uuid),
    Folder(Uuid),
    Page(Uuid),
    Deck(Uuid),
    Quiz(Uuid),
    Diagram(Uuid),
    Presentation(Uuid),
    Latex(Uuid),
    Item(i32),
}

impl TrashTarget {
    /// Its row's key, unique in its list.
    fn key(self) -> String {
        match self {
            Self::Space(id)
            | Self::Folder(id)
            | Self::Page(id)
            | Self::Deck(id)
            | Self::Quiz(id)
            | Self::Diagram(id)
            | Self::Presentation(id)
            | Self::Latex(id) => id.to_string(),
            Self::Item(number) => number.to_string(),
        }
    }

    /// Takes it out of the trash, then brings the side panel up to date:
    /// waiting for it with spaces and pages, which it lists, and not with
    /// decks, diagrams and presentations, which only change their space's
    /// count.
    fn restore(self, ctx: BoardCtx) -> impl Future<Output = Result<(), HttpError>> {
        let board = ctx.id();
        async move {
            match self {
                Self::Space(id) => {
                    api::spaces::restore_space(board, id).await?;
                    ctx.fetch_nav().await;
                }
                Self::Folder(id) => {
                    api::space_docs::restore_space_doc(board, id).await?;
                    ctx.docs.refresh(board);
                }
                Self::Page(id) => {
                    api::pages::restore_page(board, id).await?;
                    ctx.docs.refresh(board);
                }
                Self::Deck(id) => {
                    api::study::restore_deck(board, id).await?;
                    ctx.refresh_nav();
                }
                // Its deck's Quizzes page lists it again; nothing else.
                Self::Quiz(id) => api::study::restore_quiz(board, id).await?,
                Self::Diagram(id) => {
                    api::diagrams::restore_diagram(board, id).await?;
                    ctx.refresh_nav();
                }
                Self::Presentation(id) => {
                    api::slides::restore_presentation(board, id).await?;
                    ctx.refresh_nav();
                }
                Self::Latex(id) => {
                    api::latex::restore_latex_doc(board, id).await?;
                    ctx.refresh_nav();
                }
                Self::Item(number) => api::work_items::restore_work_item(board, number).await?,
            }
            Ok(())
        }
    }

    async fn delete(self, board: Uuid) -> Result<(), HttpError> {
        match self {
            Self::Space(id) => api::spaces::delete_space(board, id).await,
            Self::Folder(id) => api::space_docs::delete_space_doc(board, id).await,
            Self::Page(id) => api::pages::delete_page(board, id).await,
            Self::Deck(id) => api::study::delete_deck(board, id).await,
            Self::Quiz(id) => api::study::delete_quiz(board, id).await,
            Self::Diagram(id) => api::diagrams::delete_diagram(board, id).await,
            Self::Presentation(id) => api::slides::delete_presentation(board, id).await,
            Self::Latex(id) => api::latex::delete_latex_doc(board, id).await,
            Self::Item(number) => api::work_items::delete_work_item(board, number).await,
        }
    }
}

/// How a `TrashRow` shows one thing in the trash.
#[derive(Clone, PartialEq)]
struct TrashEntry {
    target: TrashTarget,
    /// Its icon.
    leading: Element,
    title: String,
    /// A page with no title: `title` is the stand-in, greyed.
    untitled: bool,
    /// Before the title: a work item's number.
    badge: Option<String>,
    /// After it: a space's kind.
    kind: Option<&'static str>,
    /// Under it: who trashed it when, and what went with it.
    meta: String,
    /// Where the row opens it (read-only); spaces don't open.
    link: Option<Route>,
    /// Whether you may put it back or delete it; the row has neither
    /// button otherwise.
    can_delete: bool,
    /// What Delete asks first.
    prompt: String,
}

impl TrashEntry {
    fn space(space: &TrashedSpace, ctx: BoardCtx) -> Self {
        let shown = Space {
            id: space.id,
            board_id: ctx.id(),
            kind: space.kind,
            title: space.title.clone(),
            emoji: space.emoji.clone(),
            is_public: false,
            private: space.private,
            members: space.members_only.then(Vec::new),
            created_by: None,
            home_page: None,
            count: 0,
        };
        Self {
            target: TrashTarget::Space(space.id),
            leading: rsx! { SpaceIcon { space: shown, size: 16 } },
            title: space.title.clone(),
            untitled: false,
            badge: None,
            kind: Some(space.kind.label()),
            meta: trashed_line(space.trashed_at, space.trashed_by.as_ref(), 0),
            link: None,
            // A private space is its creator's, whatever their role (and
            // only they see it).
            can_delete: space.private || ctx.can(Permission::Delete),
            prompt: "Delete it and everything in it for good?".into(),
        }
    }

    fn folder(folder: &TrashedFolder, ctx: BoardCtx) -> Self {
        Self {
            target: TrashTarget::Folder(folder.id),
            leading: rsx! { Icon { paths: icon::FOLDER, size: 16 } },
            title: folder.title.clone(),
            untitled: false,
            badge: None,
            kind: None,
            meta: format!(
                "in {} · {}",
                folder.space_title,
                trashed_line(folder.trashed_at, folder.trashed_by.as_ref(), 0)
            ),
            link: None,
            can_delete: ctx.can_in(folder.space_id, Permission::Delete),
            prompt: "Delete it and everything in it for good?".into(),
        }
    }

    fn page(page: &TrashedPage, ctx: BoardCtx) -> Self {
        Self {
            target: TrashTarget::Page(page.id),
            leading: rsx! { PageIcon { emoji: page.emoji.clone() } },
            title: page.display_title().to_owned(),
            untitled: page.title.is_empty(),
            badge: None,
            kind: None,
            meta: trashed_line(page.trashed_at, page.trashed_by.as_ref(), page.inside),
            link: Some(Route::PageView { id: ctx.id(), page: page.id }),
            can_delete: ctx.can_in(page.space_id, Permission::Delete),
            prompt: delete_prompt(page.inside),
        }
    }

    fn deck(deck: &TrashedDeck, ctx: BoardCtx) -> Self {
        let cards = if deck.cards == 1 { "1 card".to_owned() } else { format!("{} cards", deck.cards) };
        Self {
            target: TrashTarget::Deck(deck.id),
            leading: rsx! { Icon { paths: icon::DECK, size: 16 } },
            title: deck.title.clone(),
            untitled: false,
            badge: None,
            kind: None,
            meta: format!("{cards} · {}", trashed_line(deck.trashed_at, deck.trashed_by.as_ref(), 0)),
            link: Some(Route::DeckPage { id: ctx.id(), deck: deck.id }),
            can_delete: ctx.can_in(deck.space_id, Permission::Delete),
            prompt: "Delete it and its cards for good?".into(),
        }
    }

    fn quiz(quiz: &TrashedQuiz, ctx: BoardCtx) -> Self {
        let questions =
            if quiz.questions == 1 { "1 question".to_owned() } else { format!("{} questions", quiz.questions) };
        Self {
            target: TrashTarget::Quiz(quiz.id),
            leading: rsx! { Icon { paths: icon::DECK, size: 16 } },
            title: quiz.title.clone(),
            untitled: false,
            badge: None,
            kind: None,
            meta: format!(
                "{questions}, on {} · {}",
                quiz.deck_title,
                trashed_line(quiz.trashed_at, quiz.trashed_by.as_ref(), 0)
            ),
            link: Some(Route::QuizPage { id: ctx.id(), deck: quiz.deck_id, quiz: quiz.id }),
            can_delete: ctx.can_in(quiz.space_id, Permission::Delete),
            prompt: "Delete it for good? Scores on it stay.".into(),
        }
    }

    fn diagram(diagram: &TrashedDiagram, ctx: BoardCtx) -> Self {
        Self {
            target: TrashTarget::Diagram(diagram.id),
            leading: rsx! { Icon { paths: icon::DIAGRAM, size: 16 } },
            title: diagram.title.clone(),
            untitled: false,
            badge: None,
            kind: None,
            meta: format!(
                "in {} · {}",
                diagram.space_title,
                trashed_line(diagram.trashed_at, diagram.trashed_by.as_ref(), 0)
            ),
            link: Some(Route::DiagramPage { id: ctx.id(), diagram: diagram.id }),
            can_delete: ctx.can_in(diagram.space_id, Permission::Delete),
            prompt: "Delete this diagram for good?".into(),
        }
    }

    fn latex(doc: &TrashedLatexDoc, ctx: BoardCtx) -> Self {
        Self {
            target: TrashTarget::Latex(doc.id),
            leading: rsx! { Icon { paths: icon::LATEX, size: 16 } },
            title: doc.title.clone(),
            untitled: false,
            badge: None,
            kind: None,
            meta: format!("in {} · {}", doc.space_title, trashed_line(doc.trashed_at, doc.trashed_by.as_ref(), 0)),
            link: Some(Route::LatexDocPage { id: ctx.id(), doc: doc.id }),
            can_delete: ctx.can_in(doc.space_id, Permission::Delete),
            prompt: "Delete this document and its files for good?".into(),
        }
    }

    fn presentation(presentation: &TrashedPresentation, ctx: BoardCtx) -> Self {
        Self {
            target: TrashTarget::Presentation(presentation.id),
            leading: rsx! { Icon { paths: icon::SLIDES, size: 16 } },
            title: presentation.title.clone(),
            untitled: false,
            badge: None,
            kind: None,
            meta: format!(
                "in {} · {}",
                presentation.space_title,
                trashed_line(presentation.trashed_at, presentation.trashed_by.as_ref(), 0)
            ),
            link: Some(Route::PresentationPage { id: ctx.id(), presentation: presentation.id }),
            can_delete: ctx.can_in(presentation.space_id, Permission::Delete),
            prompt: "Delete this presentation for good?".into(),
        }
    }

    fn item(item: &TrashedWorkItem, ctx: BoardCtx) -> Self {
        Self {
            target: TrashTarget::Item(item.number),
            leading: rsx! { StateIcon { state: item.state, size: 16 } },
            title: item.title.clone(),
            untitled: false,
            badge: Some(format!("#{}", item.number)),
            kind: None,
            meta: trashed_line(item.trashed_at, item.trashed_by.as_ref(), 0),
            link: Some(Route::WorkItemPage { id: ctx.id(), number: item.number }),
            can_delete: ctx.can_in(item.space_id, Permission::Delete),
            prompt: "Delete for good?".into(),
        }
    }

    /// What Delete's label calls it: a work item by its number.
    fn name(&self) -> &str {
        self.badge.as_deref().unwrap_or(&self.title)
    }
}

/// One thing in the trash: its icon and title (opening it, read-only, if
/// it opens), who trashed it when, and Restore and Delete, which asks
/// first. Failures go to `error`, atop the page.
#[component]
fn TrashRow(entry: TrashEntry, error: Signal<Option<String>>, on_change: EventHandler<()>) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    // What this device has of the board's documents changes too.
    let docs = crate::device_docs::use_device_docs();
    let on_change = move |()| {
        docs.refresh(board);
        on_change.call(());
    };
    let action = Mutation { busy: use_signal(|| false), error };
    let target = entry.target;
    let name = entry.name().to_owned();
    let text = rsx! {
        {entry.leading}
        span { class: "wk-trash-text",
            span { class: if entry.untitled { "wk-row-title wk-untitled" } else { "wk-row-title" },
                if let Some(badge) = &entry.badge {
                    span { class: "wk-trash-number", "{badge}" }
                }
                "{entry.title}"
                if let Some(kind) = entry.kind {
                    span { class: "wk-trash-kind", " · {kind}" }
                }
            }
            span { class: "wk-row-when", "{entry.meta}" }
        }
    };

    rsx! {
        li { class: "wk-row wk-trash-row",
            if let Some(to) = entry.link {
                Link { class: "wk-row-link", to, {text} }
            } else {
                div { class: "wk-row-link", {text} }
            }
            if entry.can_delete {
                span { class: "wk-trash-actions",
                    ConfirmAction {
                        mutation: action,
                        prompt: entry.prompt,
                        label: "Delete",
                        busy_label: "Deleting…",
                        trigger_class: "wk-icon-button wk-delete",
                        title: "Delete for good",
                        aria_label: "Delete {name} for good",
                        before: rsx! {
                            button {
                                class: "button button-ghost button-small",
                                r#type: "button",
                                disabled: action.busy(),
                                onclick: move |_| action.run_as("put it back", target.restore(ctx), on_change),
                                Icon { paths: icon::RESTORE, size: 14 }
                                "Restore"
                            }
                        },
                        on_confirm: move |_| action.run_as("delete it", target.delete(board), on_change),
                        Icon { paths: icon::TRASH, size: 16 }
                    }
                }
            }
        }
    }
}

/// A page in the trash, opened (`meta` and `file`, as on this device):
/// what it says, with Restore and Delete for good on top. Once it's back,
/// the device's copy says so, and it opens to edit.
#[component]
pub(super) fn TrashedView(meta: DocMeta, file: PageFile) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let target = TrashTarget::Page(meta.id);
    let action = use_mutation();
    let title = display_title(&file.title).to_owned();
    let board_name = ctx.board.read().name.clone();
    let when = meta.trashed_at.map(|at| when_edited(&ago(at))).unwrap_or_default();

    rsx! {
        document::Title { "{title} (in the trash) · {board_name} · SandHouse" }
        PaneHeader {
            SpaceCrumb { space: meta.space }
            span { class: "wk-sep", "aria-hidden": "true", "›" }
            Link { class: "wk-crumb", to: Route::Trash { id: board },
                span { class: "wk-crumb-label", "Trash" }
            }
            span { class: "wk-sep", "aria-hidden": "true", "›" }
            span { class: "wk-crumb wk-crumb-here", "aria-current": "page",
                span { class: "wk-crumb-label", "{title}" }
            }
        }
        div { class: "bw-scroll",
            TrashedBanner {
                noun: "page",
                when,
                can_delete: ctx.can_in(meta.space, Permission::Delete),
                delete_prompt: "Delete it for good?",
                mutation: action,
                on_restore: move |_| action.run_as("put it back", target.restore(ctx), move |()| {}),
                on_delete: move |_| {
                    action.run_as("delete it", target.delete(board), move |()| {
                        navigator().replace(Route::Trash { id: board });
                    })
                },
            }
            ErrorLine { error: action.error(), class: "form-error wk-list-error" }
            article { class: "wk-doc",
                h1 { class: if file.title.is_empty() { "wk-title wk-title-static wk-untitled" } else { "wk-title wk-title-static" }, "{title}" }
                div { class: "wk-body", Markdown { source: file.body.clone(), empty: "This page was empty." } }
            }
        }
    }
}

/// "Spaces, pages and work items", from the trash's headings.
fn kinds_line<'a>(headings: impl Iterator<Item = &'a str>) -> String {
    // Lowercase after the first, but names like "LaTeX" stay as they are.
    let lower = |heading: &str| {
        let first = heading.split(' ').next().unwrap_or(heading);
        if first.chars().skip(1).any(char::is_uppercase) { heading.to_owned() } else { heading.to_lowercase() }
    };
    let kinds: Vec<String> =
        headings.enumerate().map(|(n, heading)| if n == 0 { heading.to_owned() } else { lower(heading) }).collect();
    match kinds.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

/// "Trashed 5m ago by maya, with 2 pages inside".
fn trashed_line(at: DateTime<Utc>, by: Option<&PublicUser>, inside: i64) -> String {
    let mut line = format!("Trashed {}", when_edited(&ago(at)));
    if let Some(by) = by {
        line.push_str(&format!(" by {}", by.display_name()));
    }
    match inside {
        0 => {}
        1 => line.push_str(", with 1 page inside"),
        n => line.push_str(&format!(", with {n} pages inside")),
    }
    line
}

/// What Delete asks first.
fn delete_prompt(inside: i64) -> String {
    match inside {
        0 => "Delete for good?".to_owned(),
        1 => "Delete it and the page inside for good?".to_owned(),
        n => format!("Delete it and the {n} pages inside for good?"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn maya() -> PublicUser {
        PublicUser { id: Uuid::nil(), username: Some("maya".to_owned()), avatar_url: None }
    }

    #[test]
    fn the_trash_says_who_when_and_whats_inside() {
        let now = Utc::now();
        assert_eq!(trashed_line(now, Some(&maya()), 0), "Trashed just now by maya");
        assert_eq!(trashed_line(now, None, 1), "Trashed just now, with 1 page inside");
        assert_eq!(trashed_line(now, Some(&maya()), 3), "Trashed just now by maya, with 3 pages inside");
        assert_eq!(delete_prompt(0), "Delete for good?");
        assert_eq!(delete_prompt(2), "Delete it and the 2 pages inside for good?");
    }

    #[test]
    fn the_empty_trash_names_every_kind() {
        let line = |headings: &[&'static str]| kinds_line(headings.iter().copied());
        assert_eq!(
            line(&[
                "Spaces",
                "Pages",
                "Decks",
                "Quizzes",
                "Diagrams",
                "Presentations",
                "LaTeX documents",
                "Work items"
            ]),
            "Spaces, pages, decks, quizzes, diagrams, presentations, LaTeX documents and work items"
        );
        assert_eq!(line(&["Spaces", "Pages"]), "Spaces and pages");
        assert_eq!(line(&["Spaces"]), "Spaces");
    }
}
