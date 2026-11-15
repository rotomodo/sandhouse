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
//! Every kind is listed by the same `TrashRow`. Documents (folders, pages,
//! decks, ...) are as this device has them (`DeviceDocs::metas`), and go
//! back from here on it like any move (`DeviceDocs::trash`); spaces and
//! work items are the server's. Another kind of document takes a line in
//! `DOC_KINDS` and in `TrashEntry::doc`.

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
        ConfirmAction, EmptyState, ErrorLine, LoadError, Loading, Mutation, PageIcon, TrashedBanner, ago,
        editor::LiveEditor,
        icon::{self, Icon},
        use_mutation,
    },
    error_text,
};
use models::{
    board::Permission,
    diagram::DIAGRAM,
    folder::FOLDER,
    latex::LATEX,
    page::{PAGE, PageFile, display_title},
    slides::PRESENTATION,
    space::{Space, TrashedSpace},
    space_doc::Kind,
    study::{DECK, QUIZ},
    sync::DocMeta,
    user::PublicUser,
    work_item::TrashedWorkItem,
};

#[component]
pub fn Trash(id: Uuid) -> Element {
    let ctx = use_board();
    // Refetched when something's dropped on the side panel's Trash.
    let thrown = (ctx.trashed)();
    let metas = ctx.docs.metas(id);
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
            let sections = trashed.sections(ctx, &metas);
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

/// The spaces and work items in the trash, as the page loads them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Trashed {
    spaces: Vec<TrashedSpace>,
    items: Vec<TrashedWorkItem>,
}

/// Each kind of document the trash lists, and its heading, in order.
fn doc_kinds() -> [(&'static dyn Kind, &'static str); 7] {
    [
        (&FOLDER, "Folders"),
        (&PAGE, "Pages"),
        (&DECK, "Decks"),
        (&QUIZ, "Quizzes"),
        (&DIAGRAM, "Diagrams"),
        (&PRESENTATION, "Presentations"),
        (&LATEX, "LaTeX documents"),
    ]
}

impl Trashed {
    async fn fetch(board: Uuid) -> Result<Self, HttpError> {
        Ok(Self {
            spaces: api::spaces::trashed_spaces(board).await?,
            items: api::work_items::trashed_work_items(board).await?,
        })
    }

    /// Each kind's heading and rows, in the order the page lists them
    /// (empty ones too: the empty trash names them all): the board's
    /// documents (`metas`) that went in on their own, most recently first.
    fn sections(&self, ctx: BoardCtx, metas: &[DocMeta]) -> Vec<(&'static str, Vec<TrashEntry>)> {
        let mut docs: Vec<&DocMeta> = metas
            .iter()
            .filter(|meta| meta.trashed_at.is_some() && ctx.space(meta.space).is_some())
            .filter(|meta| {
                let parent = meta.parent.and_then(|parent| metas.iter().find(|up| up.id == parent));
                parent.is_none_or(|parent| parent.trashed_at.is_none())
            })
            .collect();
        docs.sort_by(|a, b| b.trashed_at.cmp(&a.trashed_at));
        let mut sections = vec![("Spaces", self.spaces.iter().map(|space| TrashEntry::space(space, ctx)).collect())];
        for (kind, heading) in doc_kinds() {
            let rows = docs.iter().filter(|meta| meta.kind == kind.name());
            sections.push((heading, rows.map(|meta| TrashEntry::doc(meta, metas, ctx)).collect()));
        }
        sections.push(("Work items", self.items.iter().map(|item| TrashEntry::item(item, ctx)).collect()));
        sections
    }
}

/// Something in the trash, to put back or delete for good.
#[derive(Clone, Copy, Debug, PartialEq)]
enum TrashTarget {
    Space(Uuid),
    /// A document: a folder, a page, a deck, ...
    Doc(Uuid),
    Item(i32),
}

impl TrashTarget {
    /// Its row's key, unique in its list.
    fn key(self) -> String {
        match self {
            Self::Space(id) | Self::Doc(id) => id.to_string(),
            Self::Item(number) => number.to_string(),
        }
    }

    /// Takes it out of the trash: a document here at once (and on the
    /// server with the next push); a space, waiting for the side panel to
    /// list it again.
    fn restore(self, ctx: BoardCtx) -> impl Future<Output = Result<(), HttpError>> {
        let board = ctx.id();
        async move {
            match self {
                Self::Space(id) => {
                    api::spaces::restore_space(board, id).await?;
                    ctx.fetch_nav().await;
                }
                Self::Doc(id) => ctx.docs.trash(board, id, false),
                Self::Item(number) => api::work_items::restore_work_item(board, number).await?,
            }
            Ok(())
        }
    }

    async fn delete(self, ctx: BoardCtx) -> Result<(), HttpError> {
        let board = ctx.id();
        match self {
            Self::Space(id) => api::spaces::delete_space(board, id).await,
            Self::Doc(id) => ctx.docs.delete(board, id).await,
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
            meta: trashed_line(space.trashed_at, space.trashed_by.as_ref().map(PublicUser::display_name), 0),
            link: None,
            // A private space is its creator's, whatever their role (and
            // only they see it).
            can_delete: space.private || ctx.can(Permission::Delete),
            prompt: "Delete it and everything in it for good?".into(),
        }
    }

    /// A document (`meta`, one of `metas`).
    fn doc(meta: &DocMeta, metas: &[DocMeta], ctx: BoardCtx) -> Self {
        let board = ctx.id();
        let id = meta.id;
        let at = meta.trashed_at.unwrap_or_default();
        let by = meta.trashed_by.and_then(|by| ctx.member_name(by));
        let space = ctx.space(meta.space).map(|space| space.title).unwrap_or_default();
        let in_space = format!("in {space} · {}", trashed_line(at, by.as_deref(), 0));
        let mut entry = Self {
            target: TrashTarget::Doc(id),
            leading: rsx! { Icon { paths: icon::FOLDER, size: 16 } },
            title: meta.title.clone(),
            untitled: false,
            badge: None,
            kind: None,
            meta: in_space,
            link: None,
            can_delete: ctx.can_in(meta.space, Permission::Delete),
            prompt: "Delete it and everything in it for good?".into(),
        };
        let icon = |paths| rsx! { Icon { paths, size: 16 } };
        match meta.kind.as_str() {
            kind if kind == PAGE.name() => {
                // The pages that went in with it.
                let inside = i64::try_from(pages_with(metas, id, at)).unwrap_or(i64::MAX);
                let emoji = meta.summary["emoji"].as_str().map(str::to_owned);
                entry.leading = rsx! { PageIcon { emoji } };
                entry.title = display_title(&meta.title).to_owned();
                entry.untitled = meta.title.is_empty();
                entry.meta = trashed_line(at, by.as_deref(), inside);
                entry.link = Some(Route::PageView { id: board, page: id });
                entry.prompt = delete_prompt(inside);
            }
            kind if kind == DECK.name() => {
                entry.leading = icon(icon::DECK);
                entry.meta = format!("{} · {}", count(meta.size, "card"), trashed_line(at, by.as_deref(), 0));
                entry.link = Some(Route::DeckPage { id: board, deck: id });
                entry.prompt = "Delete it and its cards for good?".into();
            }
            kind if kind == QUIZ.name() => {
                let deck = meta.parent.unwrap_or_default();
                let deck_title = metas.iter().find(|up| up.id == deck).map(|up| up.title.clone()).unwrap_or_default();
                entry.leading = icon(icon::DECK);
                entry.meta = format!(
                    "{}, on {deck_title} · {}",
                    count(meta.size, "question"),
                    trashed_line(at, by.as_deref(), 0)
                );
                entry.link = Some(Route::QuizPage { id: board, deck, quiz: id });
                entry.prompt = "Delete it for good? Scores on it stay.".into();
            }
            kind if kind == DIAGRAM.name() => {
                entry.leading = icon(icon::DIAGRAM);
                entry.link = Some(Route::DiagramPage { id: board, diagram: id });
                entry.prompt = "Delete this diagram for good?".into();
            }
            kind if kind == PRESENTATION.name() => {
                entry.leading = icon(icon::SLIDES);
                entry.link = Some(Route::PresentationPage { id: board, presentation: id });
                entry.prompt = "Delete this presentation for good?".into();
            }
            kind if kind == LATEX.name() => {
                entry.leading = icon(icon::LATEX);
                entry.link = Some(Route::LatexDocPage { id: board, doc: id });
                entry.prompt = "Delete this document and its files for good?".into();
            }
            _ => {}
        }
        entry
    }

    fn item(item: &TrashedWorkItem, ctx: BoardCtx) -> Self {
        Self {
            target: TrashTarget::Item(item.number),
            leading: rsx! { StateIcon { state: item.state, size: 16 } },
            title: item.title.clone(),
            untitled: false,
            badge: Some(format!("#{}", item.number)),
            kind: None,
            meta: trashed_line(item.trashed_at, item.trashed_by.as_ref().map(PublicUser::display_name), 0),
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
                        on_confirm: move |_| action.run_as("delete it", target.delete(ctx), on_change),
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
    let target = TrashTarget::Doc(meta.id);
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
                    action.run_as("delete it", target.delete(ctx), move |()| {
                        navigator().replace(Route::Trash { id: board });
                    })
                },
            }
            ErrorLine { error: action.error(), class: "form-error wk-list-error" }
            article { class: "wk-doc",
                h1 { class: if file.title.is_empty() { "wk-title wk-title-static wk-untitled" } else { "wk-title wk-title-static" }, "{title}" }
                div { class: "wk-body",
                    LiveEditor { id: "trash-body", source: file.body.clone(), editable: false, empty: "This page was empty." }
                }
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

/// "1 card", "3 cards".
fn count(n: i32, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

/// The pages under page `id` that went in the trash with it, at `at`.
fn pages_with(metas: &[DocMeta], id: Uuid, at: DateTime<Utc>) -> usize {
    let mut with = vec![id];
    let mut next = 0;
    while next < with.len() {
        let parent = with[next];
        let under = metas.iter().filter(|meta| meta.parent == Some(parent) && meta.trashed_at == Some(at));
        with.extend(under.filter(|meta| meta.kind == PAGE.name()).map(|meta| meta.id));
        next += 1;
    }
    with.len() - 1
}

/// "Trashed 5m ago by maya, with 2 pages inside".
fn trashed_line(at: DateTime<Utc>, by: Option<&str>, inside: i64) -> String {
    let mut line = format!("Trashed {}", when_edited(&ago(at)));
    if let Some(by) = by {
        line.push_str(&format!(" by {by}"));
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

    #[test]
    fn the_trash_says_who_when_and_whats_inside() {
        let now = Utc::now();
        assert_eq!(trashed_line(now, Some("maya"), 0), "Trashed just now by maya");
        assert_eq!(trashed_line(now, None, 1), "Trashed just now, with 1 page inside");
        assert_eq!(trashed_line(now, Some("maya"), 3), "Trashed just now by maya, with 3 pages inside");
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
