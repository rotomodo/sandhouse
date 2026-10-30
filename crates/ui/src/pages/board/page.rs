//! `/boards/<id>/pages/<page>`: one page of a space (pages, a wiki's, a
//! study space's notes), to read and to edit, Notion style.
//! The title is always editable, and so is the body: it reads as rendered
//! Markdown, and clicking any of it types there (the live editor,
//! `components::editor`, with `/` commands, a + on each block and a
//! formatting menu on right-click).
//!
//! Edits save themselves a moment after you stop typing, and on clicking
//! away, Ctrl/Cmd+S and leaving the page, one save at a time. There's no
//! collaborative editing: whoever saves last wins, and someone else's
//! changes made while you have the page open are overwritten by your next
//! save (see `api::pages::save_page`). Every stretch of editing is kept,
//! though, in the page's history (`history.rs`).
//!
//! Viewers read it only: the title can't be typed in, nor the body.
//!
//! A wiki's pages open here too, for those who can edit the wiki (see
//! `wiki.rs`); viewers get the wiki's reader instead.

use std::{future::Future, pin::Pin};

use chrono::{DateTime, Utc};
use dioxus::{core::spawn_forever, prelude::*};
use uuid::Uuid;

use super::{
    PaneHeader, new_page, page_actions::trash, pages_space::when_edited, space::{SpaceIcon, space_route}, trash::TrashedView,
    use_board,
};
use models::{
    board::{BoardNav, Permission},
    page::{Page, PageSummary},
    user::PublicUser,
};
use crate::{
    Route,
    components::{
        ErrorLine, LoadError, Loading, NotHere, PdfButton, ago, board_page_pdf, not_found,
        editor::LiveEditor,
        icon::{self, Icon},
    },
    error_text, keyed, sleep,
};

/// How long after the last keystroke an edit saves, in milliseconds.
const AUTOSAVE_MS: u32 = 1_200;

/// The title's input, and the body's editor.
const TITLE_ID: &str = "wk-title";
const BODY_ID: &str = "wk-body";

#[component]
pub fn PageView(id: Uuid, page: Uuid) -> Element {
    let mut loaded = use_server_future(use_reactive!(|(id, page)| async move {
        api::pages::get_page(id, page)
            .await
            .map_err(not_found)
    }))?;

    match &*loaded.read() {
        // Keyed, so moving to another page starts fresh (and the one you're
        // leaving saves).
        Some(Ok(found)) if found.id == page && found.trashed_at.is_some() => keyed(rsx! {
            TrashedView { key: "{found.id}-trashed", page: found.clone(), on_restored: move |_| loaded.restart() }
        }),
        Some(Ok(found)) if found.id == page => keyed(rsx! { PageEditor { key: "{found.id}", page: found.clone() } }),
        None | Some(Ok(_)) => rsx! {
            PaneHeader { span { class: "wk-crumb", "Pages" } }
            Loading {}
        },
        Some(Err((true, _))) => rsx! {
            PaneHeader { span { class: "wk-crumb", "Pages" } }
            div { class: "bw-scroll",
                NotHere { icon: icon::PAGE, noun: "page", back: Route::BoardPage { id },
                    hint: "It may have been deleted for good, along with the page or space it was in.",
                }
            }
        },
        Some(Err((false, err))) => rsx! {
            PaneHeader { span { class: "wk-crumb", "Pages" } }
            LoadError { what: "open this page", err }
        },
    }
}

/// The page's space, the first breadcrumb, leading back to it. Just
/// "Pages" if the space isn't in the side panel (it's in the trash).
#[component]
pub(super) fn SpaceCrumb(space: Uuid) -> Element {
    let ctx = use_board();
    match ctx.space(space) {
        Some(space) => rsx! {
            Link { class: "wk-crumb", to: space_route(&space),
                SpaceIcon { space: space.clone(), size: 16 }
                span { class: "wk-crumb-label", "{space.title}" }
            }
        },
        None => rsx! {
            span { class: "wk-crumb",
                Icon { paths: icon::PAGE, size: 16 }
                span { class: "wk-crumb-label", "Pages" }
            }
        },
    }
}

/// Where a save is at, for the quiet note under the title.
#[derive(Clone, PartialEq)]
enum SaveState {
    Idle,
    Saving,
    Saved,
    Failed(String),
}

/// The page as you're editing it, and what's been saved. `Copy`, so every
/// handler can hold it.
#[derive(Clone, Copy)]
struct Draft {
    board: Uuid,
    page: Uuid,
    title: Signal<String>,
    body: Signal<String>,
    /// The title (trimmed) and body the server has, as of the last save.
    saved: Signal<(String, String)>,
    state: Signal<SaveState>,
    in_flight: Signal<bool>,
    /// Something asked to save while a save was in flight; it goes next.
    again: Signal<bool>,
    /// Counts edits, so a delayed save can tell it's been overtaken.
    edits: Signal<u64>,
    /// When it was last edited, and by whom.
    edited: Signal<(DateTime<Utc>, Option<PublicUser>)>,
    /// Set once it's deleted, so nothing tries to save it again.
    deleted: Signal<bool>,
    nav: Signal<BoardNav>,
}

impl Draft {
    /// What's typed, as it would be saved, if it differs from what's saved.
    fn unsaved(&self) -> Option<(String, String)> {
        let title = self.title.try_peek().ok()?.trim().to_owned();
        let body = self.body.try_peek().ok()?.clone();
        let saved = self.saved.try_peek().ok()?;
        (saved.0 != title || saved.1 != body).then_some((title, body))
    }

    /// After a keystroke: saves once typing pauses.
    fn edited(self) {
        let mut edits = self.edits;
        edits += 1;
        let seen = *edits.peek();
        spawn(async move {
            sleep(AUTOSAVE_MS).await;
            if *edits.peek() == seen {
                self.save();
            }
        });
    }

    /// Saves now, unless there's nothing new; if a save is in flight, once
    /// it's back.
    fn save(self) {
        let (mut state, mut in_flight, mut again, mut saved, mut edited) =
            (self.state, self.in_flight, self.again, self.saved, self.edited);
        if *self.deleted.peek() {
            return;
        }
        if *in_flight.peek() {
            again.set(true);
            return;
        }
        let Some((title, body)) = self.unsaved() else {
            return;
        };
        if let Err(err) = Page::validate(&title, &body) {
            state.set(SaveState::Failed(err));
            return;
        }
        in_flight.set(true);
        state.set(SaveState::Saving);
        spawn(async move {
            let result = api::pages::save_page(self.board, self.page, title.clone(), body.clone()).await;
            in_flight.set(false);
            match result {
                Ok(page) => {
                    saved.set((title, body));
                    edited.set((page.updated_at, page.updated_by.clone()));
                    patch_nav(self.nav, &page);
                    state.set(SaveState::Saved);
                }
                Err(err) => state.set(SaveState::Failed(error_text(&err))),
            }
            if *again.peek() {
                again.set(false);
                self.save();
            }
        });
    }

    /// Ends any typing and saves it, waiting for the save: so an export
    /// is of the page as it's shown. Leaving a block being edited renders
    /// it again and writes its Markdown back, so that goes first.
    async fn flush(self) {
        document::eval("document.activeElement?.blur?.();");
        sleep(150).await;
        self.save();
        // Saves take well under a second; don't hold the export forever.
        for _ in 0..200 {
            if !self.in_flight.try_peek().is_ok_and(|in_flight| *in_flight) {
                break;
            }
            sleep(50).await;
        }
    }

    /// On the way out (to another page, or off the board): sends what
    /// hasn't been saved yet. On the app's root, since this page's own
    /// tasks are cancelled as it goes.
    fn save_on_leave(self) {
        match self.deleted.try_peek() {
            Ok(deleted) if !*deleted => {}
            _ => return,
        }
        let Some((title, body)) = self.unsaved() else {
            return;
        };
        if Page::validate(&title, &body).is_err() {
            return;
        }
        let (board, page, nav) = (self.board, self.page, self.nav);
        spawn_forever(async move {
            if let Ok(page) = api::pages::save_page(board, page, title, body).await {
                patch_nav(nav, &page);
            }
        });
    }
}

/// Shows a saved page's title and time in the side panel's tree, without
/// refetching it. Quietly does nothing if the board's been left since.
fn patch_nav(nav: Signal<BoardNav>, page: &Page) {
    let mut nav = nav;
    let Ok(mut nav) = nav.try_write() else {
        return;
    };
    if let Some(summary) = nav.pages.iter_mut().find(|summary| summary.id == page.id) {
        summary.title = page.title.clone();
        summary.updated_at = page.updated_at;
    }
}

#[component]
fn PageEditor(page: Page) -> Element {
    let ctx = use_board();
    let board = ctx.id();
    let page_id = page.id;
    let space_id = page.space_id;
    let can_edit = ctx.can_in(space_id, Permission::Edit);
    let can_delete = ctx.can_in(space_id, Permission::Delete);
    let space = ctx.space(space_id);
    let is_wiki = space.as_ref().is_some_and(|space| space.kind.reads_as_wiki());
    let is_public_wiki = is_wiki && space.as_ref().is_some_and(|space| space.is_public);
    // A wiki page's [[links]], resolved against its wiki's pages, so the
    // preview shows them as the reader will.
    let links = if is_wiki {
        let nav = ctx.nav.read();
        let pages: Vec<PageSummary> = nav.pages.iter().filter(|page| page.space_id == space_id).cloned().collect();
        models::wiki::link_table(&pages, |page| Route::WikiReader { id: board, page: page.id }.to_string())
    } else {
        Vec::new()
    };
    let draft = Draft {
        board,
        page: page_id,
        title: use_signal(|| page.title.clone()),
        body: use_signal(|| page.body.clone()),
        saved: use_signal(|| (page.title.clone(), page.body.clone())),
        state: use_signal(|| SaveState::Idle),
        in_flight: use_signal(|| false),
        again: use_signal(|| false),
        edits: use_signal(|| 0),
        edited: use_signal(|| (page.updated_at, page.updated_by.clone())),
        deleted: use_signal(|| false),
        nav: ctx.nav,
    };
    let (mut title, mut body) = (draft.title, draft.body);
    // Bumped by Enter in the title, to go on to the body.
    let mut to_body = use_signal(|| 0u64);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    use_drop(move || draft.save_on_leave());

    // Renamed from the side panel (or by someone else, seen in the panel's
    // next fetch): take the new title, unless one's being typed here. Only
    // a rename newer than what's open, so a fetch that left before this
    // page's last save can't put an old title back.
    use_effect(move || {
        let renamed = ctx.nav.read().pages.iter().find(|p| p.id == page_id).map(|p| (p.title.clone(), p.updated_at));
        let Some((renamed, at)) = renamed else {
            return;
        };
        let (mut saved, mut edited) = (draft.saved, draft.edited);
        let saved_title = saved.peek().0.clone();
        if renamed != saved_title && at > edited.peek().0 && title.peek().trim() == saved_title {
            title.set(renamed.clone());
            saved.write().0 = renamed;
            edited.write().0 = at;
        }
    });

    // A new, empty page: straight to its title.
    use_effect(move || {
        if can_edit && title.peek().is_empty() && body.peek().is_empty() {
            document::eval(&format!("document.getElementById('{TITLE_ID}')?.focus();"));
        }
    });

    let mut add_subpage = move |parent: Uuid| {
        if busy() {
            return;
        }
        busy.set(true);
        error.set(None);
        spawn(async move {
            if let Err(err) = new_page(ctx, space_id, Some(parent)).await {
                error.set(Some(format!("Couldn't add a page: {err}")));
            }
            busy.set(false);
        });
    };

    // From the side panel's tree: where this page sits, and what's in it.
    let (trail, children, below) = {
        let nav = ctx.nav.read();
        let parent = nav.pages.iter().find(|p| p.id == page_id).map_or(page.parent_id, |p| p.parent_id);
        let trail: Vec<PageSummary> = ancestors(&nav.pages, parent).into_iter().cloned().collect();
        let children: Vec<PageSummary> = nav.pages.iter().filter(|p| p.parent_id == Some(page_id)).cloned().collect();
        (trail, children, count_descendants(&nav.pages, page_id))
    };

    // Into the trash, with the pages under it; then on to the page it was
    // in. Nothing to confirm: it can be put back from there.
    let to_trash = move |_| {
        if busy() {
            return;
        }
        busy.set(true);
        let mut deleted = draft.deleted;
        deleted.set(true);
        spawn(async move {
            if let Err(err) = trash(ctx, page_id, Some(page_id)).await {
                deleted.set(false);
                error.set(Some(format!("Couldn't move this page to the trash: {err}")));
            }
            busy.set(false);
        });
    };

    // Ctrl/Cmd+S anywhere on the page saves (and keeps the browser's Save
    // dialog away).
    let shortcuts = move |event: KeyboardEvent| {
        if command(&event) && matches!(event.key(), Key::Character(c) if c.eq_ignore_ascii_case("s")) {
            event.prevent_default();
            draft.save();
        }
    };

    let current_title = title.read().clone();
    let shown_title = if current_title.trim().is_empty() { "Untitled".to_owned() } else { current_title.trim().to_owned() };
    let board_name = ctx.board.read().name.clone();
    let (edited_at, edited_by) = draft.edited.read().clone();
    let byline = match &edited_by {
        Some(user) => format!("Edited {} by {}", when_edited(&ago(edited_at)), user.display_name()),
        None => format!("Edited {}", when_edited(&ago(edited_at))),
    };
    let status = match &*draft.state.read() {
        SaveState::Idle => String::new(),
        SaveState::Saving => "Saving…".to_owned(),
        SaveState::Saved => "Saved".to_owned(),
        SaveState::Failed(err) => format!("Couldn't save: {err}"),
    };
    let failed = matches!(*draft.state.read(), SaveState::Failed(_));
    let source = body.read().clone();
    let mid = trail.len().saturating_sub(1);

    rsx! {
        document::Title { "{shown_title} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                // A public wiki's page: how anyone with the link (and search
                // engines) reads it, in a new tab so the editing stays put.
                if is_public_wiki {
                    Link {
                        class: "button button-ghost button-small wk-head-button wr-public-badge",
                        to: Route::PublicWikiPage { space: space_id, page: page_id },
                        new_tab: true,
                        title: "This wiki is public: read this page as anyone with the link does",
                        Icon { paths: icon::LINK_OUT, size: 14 }
                        span { class: "wk-head-label", "Public" }
                    }
                }
                if can_edit {
                    button {
                        class: "button button-ghost button-small wk-head-button",
                        r#type: "button",
                        title: "Add a page inside this one",
                        "aria-label": "Add subpage",
                        disabled: busy(),
                        onclick: move |_| add_subpage(page_id),
                        Icon { paths: icon::PLUS, size: 14 }
                        span { class: "wk-head-label", "Add subpage" }
                    }
                }
                PdfButton {
                    class: "wk-icon-button",
                    href: board_page_pdf(board, page_id),
                    title: shown_title.clone(),
                    onerror: move |err| error.set(Some(err)),
                    before: Some(Callback::new(move |_| Box::pin(draft.flush()) as Pin<Box<dyn Future<Output = ()>>>)),
                }
                Link { class: "wk-icon-button", to: Route::History { id: board, page: page_id },
                    title: "History",
                    "aria-label": "History",
                    Icon { paths: icon::HISTORY, size: 16 }
                }
                if can_delete {
                    button {
                        class: "wk-icon-button wk-delete",
                        r#type: "button",
                        title: "{trash_label(below)}",
                        "aria-label": "{trash_label(below)}",
                        disabled: busy(),
                        onclick: to_trash,
                        Icon { paths: icon::TRASH, size: 16 }
                    }
                }
            },
            SpaceCrumb { space: space_id }
            // On narrow screens the pages between "Pages" and the parent
            // fold into "…".
            for (i, ancestor) in trail.iter().enumerate() {
                span { key: "{ancestor.id}", class: if i < mid { "wk-crumb-step wk-crumb-mid" } else { "wk-crumb-step" },
                    if i == mid && mid > 0 {
                        span { class: "wk-crumb-more", "aria-hidden": "true",
                            span { class: "wk-sep", "›" }
                            "…"
                        }
                    }
                    span { class: "wk-sep", "aria-hidden": "true", "›" }
                    Link { class: "wk-crumb", to: Route::PageView { id: board, page: ancestor.id },
                        span { class: "wk-crumb-label", "{ancestor.display_title()}" }
                    }
                }
            }
            span { class: "wk-sep", "aria-hidden": "true", "›" }
            span { class: "wk-crumb wk-crumb-here", "aria-current": "page",
                span { class: "wk-crumb-label", "{shown_title}" }
            }
        }

        div { class: "bw-scroll",
            article { class: "wk-doc", onkeydown: shortcuts,
                input {
                    id: TITLE_ID,
                    class: "wk-title",
                    r#type: "text",
                    value: "{title}",
                    placeholder: "Untitled",
                    maxlength: Page::MAX_TITLE as i64,
                    readonly: !can_edit,
                    "aria-label": "Title",
                    oninput: move |event| {
                        title.set(event.value());
                        draft.edited();
                    },
                    // Enter goes on to the body, as in Notion.
                    onkeydown: move |event| {
                        if event.key() == Key::Enter && can_edit {
                            event.prevent_default();
                            to_body += 1;
                        }
                    },
                }
                div { class: "wk-meta",
                    span { class: "wk-byline", "{byline}" }
                    span { class: if failed { "wk-status wk-status-failed" } else { "wk-status" }, role: "status", "{status}" }
                }

                div { class: "wk-body",
                    LiveEditor {
                        id: BODY_ID,
                        source,
                        editable: can_edit,
                        wiki_links: is_wiki.then(|| links.clone()),
                        empty: "Nothing's been written here yet.",
                        start: to_body,
                        on_change: move |text: String| {
                            body.set(text);
                            draft.edited();
                        },
                        on_leave: move |_| draft.save(),
                    }
                }

                ErrorLine { error: error() }

                section { class: "wk-children", "aria-label": "Pages inside",
                    if can_edit || !children.is_empty() {
                        h2 { "Pages inside" }
                    }
                    if !children.is_empty() {
                        ul { class: "wk-children-list",
                            for child in children {
                                li { key: "{child.id}",
                                    Link { class: "wk-child", to: Route::PageView { id: board, page: child.id },
                                        Icon { paths: icon::PAGE, size: 16 }
                                        span { class: if child.title.is_empty() { "wk-child-title wk-untitled" } else { "wk-child-title" },
                                            "{child.display_title()}"
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if can_edit {
                        button { class: "wk-text-button wk-add-inside", r#type: "button", disabled: busy(), onclick: move |_| add_subpage(page_id),
                            Icon { paths: icon::PLUS, size: 14 }
                            "Add a page inside"
                        }
                    }
                }
            }
        }
    }
}

/// Ctrl, or Cmd on a Mac.
fn command(event: &KeyboardEvent) -> bool {
    let modifiers = event.modifiers();
    modifiers.contains(Modifiers::CONTROL) || modifiers.contains(Modifiers::META)
}

/// What the trash button says it does.
fn trash_label(below: usize) -> String {
    match below {
        0 => "Move to trash".to_owned(),
        1 => "Move to trash, with the page under it".to_owned(),
        n => format!("Move to trash, with the {n} pages under it"),
    }
}

/// The pages above the one whose parent is `parent`, top first. Bounded, in
/// case of a cycle.
fn ancestors(pages: &[PageSummary], parent: Option<Uuid>) -> Vec<&PageSummary> {
    let mut chain = Vec::new();
    let mut at = parent;
    while let Some(id) = at {
        let Some(page) = pages.iter().find(|p| p.id == id) else {
            break;
        };
        if chain.len() == pages.len() {
            break;
        }
        chain.push(page);
        at = page.parent_id;
    }
    chain.reverse();
    chain
}

/// How many pages sit somewhere under `page`: what trashing it takes along.
fn count_descendants(pages: &[PageSummary], page: Uuid) -> usize {
    let mut found: Vec<Uuid> = Vec::new();
    let mut next = vec![page];
    while let Some(id) = next.pop() {
        for child in pages.iter().filter(|p| p.parent_id == Some(id)) {
            // Each page once, so a cycle ends.
            if child.id != page && !found.contains(&child.id) {
                found.push(child.id);
                next.push(child.id);
            }
        }
    }
    found.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(id: u128, parent: Option<u128>) -> PageSummary {
        PageSummary {
            id: Uuid::from_u128(id),
            space_id: Uuid::nil(),
            parent_id: parent.map(Uuid::from_u128),
            title: format!("p{id}"),
            updated_at: Utc::now(),
        }
    }

    #[test]
    fn breadcrumbs_run_from_the_top() {
        let pages = [page(1, None), page(2, Some(1)), page(3, Some(2))];
        let titles: Vec<&str> = ancestors(&pages, Some(Uuid::from_u128(3))).iter().map(|p| p.title.as_str()).collect();
        assert_eq!(titles, ["p1", "p2", "p3"]);
        assert!(ancestors(&pages, None).is_empty());
        // A cycle stops.
        let cycle = [page(1, Some(2)), page(2, Some(1))];
        assert_eq!(ancestors(&cycle, Some(Uuid::from_u128(1))).len(), 2);
    }

    #[test]
    fn descendants_are_counted_all_the_way_down() {
        let pages = [page(1, None), page(2, Some(1)), page(3, Some(2)), page(4, Some(1)), page(5, None)];
        let id = Uuid::from_u128;
        assert_eq!(count_descendants(&pages, id(1)), 3);
        assert_eq!(count_descendants(&pages, id(2)), 1);
        assert_eq!(count_descendants(&pages, id(5)), 0);
        let cycle = [page(1, Some(2)), page(2, Some(1))];
        assert_eq!(count_descendants(&cycle, id(1)), 1);
    }

    #[test]
    fn the_trash_button_counts_whats_under_it() {
        assert_eq!(trash_label(0), "Move to trash");
        assert_eq!(trash_label(1), "Move to trash, with the page under it");
        assert_eq!(trash_label(4), "Move to trash, with the 4 pages under it");
    }
}
