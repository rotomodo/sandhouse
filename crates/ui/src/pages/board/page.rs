//! `/boards/<id>/pages/<page>`: one page of a space (pages, a wiki's, a
//! study space's notes), to read and to edit, Notion style.
//! The title is always editable, and so is the body: it reads as rendered
//! Markdown, and clicking any of it types there (the live editor,
//! `components::editor`, with `/` commands, a + on each block and a
//! formatting menu on right-click).
//!
//! Everyone with the page open edits it together. Typing goes out a moment
//! after each keystroke as small edits that merge with everyone else's
//! (`page_sync`, `models::collab`), so nobody's typing is lost or saved
//! over, however many are at it. Others' edits come in as they're made
//! (the gateway's `Topic::Page`, or every few seconds without it) and show
//! as soon as you're not typing in the block they're in. Edits that haven't
//! reached the server are kept on the device, and go the next time the page
//! is open there. The title saves on its own (`rename_page`). Every stretch
//! of editing is kept in the page's history (`history.rs`).
//!
//! Viewers read it only, kept up to date the same way.
//!
//! A wiki's pages open here too, for those who can edit the wiki (see
//! `wiki.rs`); viewers get the wiki's reader instead.

use std::{future::Future, pin::Pin};

use chrono::{DateTime, Utc};
use dioxus::{core::spawn_forever, prelude::*};
use uuid::Uuid;

use super::shared_text::{CHECK_MS, Hooks, SharedText, SyncState, use_shared_text};
use super::{
    PaneHeader, new_page,
    page_actions::trash,
    pages_space::when_edited,
    space::{SpaceIcon, space_route},
    templates::template_source,
    trash::TrashedView,
    use_board,
    wiki::is_home,
    work_item::grow,
};
use crate::{
    Route,
    cache::{Key as CacheKey, Restart, use_cache, use_cached},
    components::{
        Dropdown, DropdownAction, DropdownLink, EmojiPicker, ErrorLine, LoadError, Loading, NotHere, PageIcon,
        PdfButton, PdfMenuItem, PopoverDialog, PublicButton, ago, board_page_pdf,
        editor::LiveEditor,
        icon::{self, Icon},
        item_links::{use_link_source, use_links_in},
        not_found,
        pictures::{PictureTarget, use_pictures},
        popover,
    },
    error_text,
    gateway::use_topic,
    keyed,
    pages::public_wiki::{ReadAt, SearchPlace, WikiSearch},
    shell::use_me,
    sleep,
};
use models::{
    board::{BoardNav, Permission},
    collab::DocOf,
    gateway::Topic,
    item::{ItemKind, ItemRef},
    page::{Page, PageSummary},
    user::PublicUser,
};

/// How long after the last keystroke in the title it saves: it isn't
/// merged, so it waits for a pause.
const TITLE_MS: u32 = 800;
/// How long others' edits gather before the page is fetched for who made
/// them.
const REFRESH_MS: u32 = 2_000;

/// The title's input, and the body's editor.
const TITLE_ID: &str = "wk-title";
const BODY_ID: &str = "wk-body";
/// Where the page's icon is picked.
const ICON_DIALOG: &str = "page-icon-dialog";

#[component]
pub fn PageView(id: Uuid, page: Uuid) -> Element {
    // A page seen before shows at once, from the cache (its body read only
    // until its document opens, as always), and `PageEditor` checks it
    // again.
    let loaded = use_cached(
        (id, page),
        |(_, page)| CacheKey::Page(*page),
        |_| true,
        |(id, page)| async move { api::pages::get_page(id, page).await.map_err(not_found) },
    )?;
    let restart = loaded.restarter();
    let stale = loaded.stale;

    match &loaded.result {
        // Keyed, so moving to another page starts fresh (and the one you're
        // leaving saves).
        Some(Ok(found)) if found.id == page && found.trashed_at.is_some() => {
            let restart = restart.clone();
            keyed(rsx! {
                TrashedView { key: "{found.id}-trashed", page: found.clone(), on_restored: move |_| restart.restart() }
            })
        }
        Some(Ok(found)) if found.id == page => keyed(rsx! {
            PageEditor { key: "{found.id}", page: found.clone(), stale, restart }
        }),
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

/// The page as you're editing it: its body, edited together
/// (`SharedText`), and its title, which saves on its own. `Copy`, so every
/// handler can hold it.
#[derive(Clone, Copy)]
struct Draft {
    board: Uuid,
    page: Uuid,
    text: SharedText,
    title: Signal<String>,
    /// The title as the server has it (or will, once a rename lands).
    saved_title: Signal<String>,
    /// Counts keystrokes in the title, so a delayed save can tell it's
    /// been overtaken.
    title_edits: Signal<u64>,
    /// A fetch of the page (for its byline and title) is coming.
    refreshing: Signal<bool>,
    /// When it was last edited, and by whom.
    edited: Signal<(DateTime<Utc>, Option<PublicUser>)>,
    nav: Signal<BoardNav>,
    /// Who's typing here, for the byline after a save.
    me: Signal<Option<PublicUser>>,
}

impl Draft {
    fn set_state(self, next: SyncState) {
        let mut state = self.text.state;
        if *state.peek() != next {
            state.set(next);
        }
    }

    /// An edit landed: the byline's yours, and the side panel's time.
    fn saved(self, at: DateTime<Utc>) {
        let mut edited = self.edited;
        edited.set((at, self.me.peek().clone()));
        patch_nav(self.nav, self.page, None, at);
    }

    /// The page as the server has it, for its byline and title: once
    /// things go quiet for a moment, so someone typing away elsewhere
    /// isn't a fetch per keystroke.
    fn refresh(self) {
        let mut refreshing = self.refreshing;
        if *refreshing.peek() {
            return;
        }
        refreshing.set(true);
        spawn(async move {
            sleep(REFRESH_MS).await;
            refreshing.set(false);
            let Ok(latest) = api::pages::get_page(self.board, self.page).await else {
                return;
            };
            self.took(latest);
        });
    }

    /// The page as the server has it now: who edited it last, and their
    /// title if this one's untouched. The body comes through its document.
    fn took(self, latest: Page) {
        let mut edited = self.edited;
        if latest.updated_at >= edited.peek().0 {
            edited.set((latest.updated_at, latest.updated_by.clone()));
        }
        patch_nav(self.nav, self.page, Some(&latest.title), latest.updated_at);
        // Someone else's title, if this one's untouched.
        let (mut title, mut saved_title) = (self.title, self.saved_title);
        let untouched = title.peek().trim() == saved_title.peek().as_str();
        if untouched && *saved_title.peek() != latest.title {
            title.set(latest.title.clone());
            saved_title.set(latest.title);
        }
    }

    /// After a keystroke in the title: saved once typing pauses.
    fn typed_title(self, text: String) {
        let (mut title, mut edits) = (self.title, self.title_edits);
        title.set(text);
        edits += 1;
        let seen = *edits.peek();
        spawn(async move {
            sleep(TITLE_MS).await;
            if *edits.peek() == seen {
                self.save_title();
            }
        });
    }

    /// Renames the page, if the title's changed.
    fn save_title(self) {
        let mut saved_title = self.saved_title;
        let Ok(title) = self.title.try_peek().map(|title| title.trim().to_owned()) else {
            return;
        };
        if title == *saved_title.peek() {
            return;
        }
        if let Err(err) = Page::validate(&title, "") {
            return self.set_state(SyncState::Failed(err));
        }
        let before = saved_title.replace(title.clone());
        spawn(async move {
            match api::pages::rename_page(self.board, self.page, title.clone()).await {
                Ok(()) => {
                    patch_nav(self.nav, self.page, Some(&title), Utc::now());
                    if !matches!(*self.text.state.peek(), SyncState::Saving | SyncState::Failed(_)) {
                        self.set_state(SyncState::Saved);
                    }
                }
                Err(err) => {
                    if *saved_title.peek() == title {
                        saved_title.set(before);
                    }
                    self.set_state(SyncState::Failed(error_text(&err)));
                }
            }
        });
    }

    /// Ctrl/Cmd+S: everything, now.
    fn save(self) {
        self.text.push();
        self.save_title();
    }

    /// Ends any typing and sends it, waiting until it's landed: so an
    /// export is of the page as it's shown. Leaving a block being edited
    /// renders it again and writes its Markdown back, so that goes first.
    async fn flush(self) {
        document::eval("document.activeElement?.blur?.();");
        sleep(150).await;
        self.save();
        // Sends take well under a second; don't hold the export forever.
        for _ in 0..200 {
            if !self.text.unsaved() {
                break;
            }
            sleep(50).await;
        }
    }

    /// On the way out (to another page, or off the board): sends what of
    /// the body hasn't been confirmed yet (`SharedText::leave`), and the
    /// title, on the app's root, since this page's own tasks go with it.
    fn save_on_leave(self) {
        let (page, nav) = (self.page, self.nav);
        self.text.leave_then(move |at| patch_nav(nav, page, None, at));
        let title = match (self.title.try_peek(), self.saved_title.try_peek()) {
            (Ok(title), Ok(saved)) if title.trim() != saved.as_str() && Page::validate(title.trim(), "").is_ok() => {
                Some(title.trim().to_owned())
            }
            _ => None,
        };
        let Some(title) = title else {
            return;
        };
        let board = self.board;
        spawn_forever(async move {
            if api::pages::rename_page(board, page, title.clone()).await.is_ok() {
                patch_nav(nav, page, Some(&title), Utc::now());
            }
        });
    }
}

/// Shows a page's new title (if it has one) and time in the side panel's
/// tree, without refetching it. Quietly does nothing if the board's been
/// left since.
fn patch_nav(nav: Signal<BoardNav>, page: Uuid, title: Option<&str>, at: DateTime<Utc>) {
    let mut nav = nav;
    let Ok(mut nav) = nav.try_write() else {
        return;
    };
    if let Some(summary) = nav.pages.iter_mut().find(|summary| summary.id == page) {
        if let Some(title) = title {
            summary.title = title.to_owned();
        }
        summary.updated_at = summary.updated_at.max(at);
    }
}

/// Shows a page's new icon in the side panel's tree, without refetching it.
fn patch_nav_emoji(nav: Signal<BoardNav>, page: Uuid, emoji: Option<String>) {
    let mut nav = nav;
    let Ok(mut nav) = nav.try_write() else {
        return;
    };
    if let Some(summary) = nav.pages.iter_mut().find(|summary| summary.id == page) {
        summary.emoji = emoji;
    }
}

/// `stale`: shown from the cache, so it's checked again at once: `restart`
/// loads it again if it's gone or in the trash since.
#[component]
fn PageEditor(page: Page, stale: bool, restart: Restart) -> Element {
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
    // The wiki's home page has a search box atop it, as in the reader.
    let (links, home) = if is_wiki {
        let nav = ctx.nav.read();
        let pages: Vec<PageSummary> = nav.pages.iter().filter(|page| page.space_id == space_id).cloned().collect();
        let links = models::wiki::link_table(&pages, |page| Route::WikiReader { id: board, page: page.id }.to_string());
        (links, is_home(space.as_ref(), &pages, page_id))
    } else {
        (Vec::new(), false)
    };
    let me = use_me().map(PublicUser::from);
    // The body's hooks reach the draft that holds it through here.
    let mut built = use_signal(|| None::<Draft>);
    let hooks = Hooks {
        saved: Some(use_callback(move |at| {
            if let Some(draft) = *built.peek() {
                draft.saved(at);
            }
        })),
        // Who it was, and any new title.
        heard: Some(use_callback(move |()| {
            if let Some(draft) = *built.peek() {
                draft.refresh();
            }
        })),
        ..Hooks::default()
    };
    let draft = Draft {
        board,
        page: page_id,
        text: use_shared_text(board, Some(DocOf::Page(page_id)), &page.body, hooks),
        title: use_signal(|| page.title.clone()),
        saved_title: use_signal(|| page.title.clone()),
        title_edits: use_signal(|| 0),
        refreshing: use_signal(|| false),
        edited: use_signal(|| (page.updated_at, page.updated_by.clone())),
        nav: ctx.nav,
        me: use_signal(|| me),
    };
    if built.peek().is_none() {
        built.set(Some(draft));
    }
    let title = draft.title;
    // The title box fits its title as it changes, typed here or by others.
    use_effect(move || {
        title.read();
        grow(TITLE_ID);
    });
    // Its links to other things, looked up as its readers see them, and
    // made with `/link`.
    let item_links = use_link_source(board, ItemRef::new(ItemKind::Page, page_id), false);
    use_links_in(item_links, draft.text.shown.read().clone());
    // Where `/image` keeps its pictures.
    use_pictures(PictureTarget::Page { board, page: page_id });
    // What `/template` offers: the board's templates.
    let templates = template_source(ctx, space_id, page_id);
    use_context_provider(|| templates);
    // Marked as a template (from the ⋯ menu, here or elsewhere).
    let is_template = ctx.nav.read().pages.iter().find(|p| p.id == page_id).map_or(page.is_template, |p| p.is_template);
    // Its limit on who sees it (from the ⋯ menu's Visibility), as the side
    // panel has it: a badge that opens it again.
    let summary = ctx.nav.read().pages.iter().find(|p| p.id == page_id).cloned();
    let limit = summary.as_ref().map_or(page.limit, |p| p.limit);
    let can_limit = summary.as_ref().is_some_and(|summary| super::visibility::can_limit(ctx, summary));
    // Bumped by Enter in the title, to go on to the body.
    let mut to_body = use_signal(|| 0u64);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut emoji = use_signal(|| page.emoji.clone());

    use_drop(move || draft.save_on_leave());

    // Someone else's icon, seen in the side panel's next fetch.
    use_effect(move || {
        let theirs = ctx.nav.read().pages.iter().find(|p| p.id == page_id).map(|p| p.emoji.clone());
        if let Some(theirs) = theirs
            && *emoji.peek() != theirs
        {
            emoji.set(theirs);
        }
    });

    // A new icon (or none) shows at once, here and in the side panel, and
    // goes back if it can't be saved.
    let pick_emoji = move |picked: Option<String>| {
        popover::hide(ICON_DIALOG);
        if picked == *emoji.peek() {
            return;
        }
        let before = emoji.replace(picked.clone());
        patch_nav_emoji(ctx.nav, page_id, picked.clone());
        error.set(None);
        spawn(async move {
            if let Err(err) = api::pages::set_page_emoji(board, page_id, picked).await {
                emoji.set(before.clone());
                patch_nav_emoji(ctx.nav, page_id, before);
                error.set(Some(format!("Couldn't change the icon: {}", error_text(&err))));
            }
        });
    };

    // The page's document, once it's on screen (it reads what's kept on
    // the device, which only the browser and the apps have).
    use_effect(move || draft.text.start());

    // Shown from the cache: the page may have gone in the trash, or been
    // deleted, since; else a new title or editor shows. Can't reach the
    // server: what's kept stays up.
    let cache = use_cache();
    use_future(move || {
        let restart = restart.clone();
        async move {
            if !stale {
                return;
            }
            match api::pages::get_page(board, page_id).await {
                Ok(latest) if latest.trashed_at.is_some() => restart.restart(),
                Ok(latest) => draft.took(latest),
                Err(err) if err.status == StatusCode::NOT_FOUND => restart.restart(),
                Err(_) => {}
            }
        }
    });
    // What's shown is what's kept, so coming back shows the latest.
    use_effect(move || {
        let body = draft.text.shown.read().clone();
        let title = draft.saved_title.read().clone();
        let (updated_at, updated_by) = draft.edited.read().clone();
        let picked = emoji.read().clone();
        cache.update::<Page>(&CacheKey::Page(page_id), |kept| {
            kept.body = body;
            kept.title = title;
            kept.updated_at = updated_at;
            kept.updated_by = updated_by;
            kept.emoji = picked;
        });
    });

    // Others' edits: as the gateway says there are some, or every few
    // seconds without it.
    let news = use_topic(Topic::Page(page_id));
    use_future(move || async move {
        loop {
            news.changed(CHECK_MS).await;
            draft.text.pull().await;
        }
    });

    // Renamed from the side panel (or by someone else, seen in the panel's
    // next fetch): fetch it now. Only for a change newer than what's open,
    // so the panel catching up on this page's own edits doesn't.
    use_effect(move || {
        let at = ctx.nav.read().pages.iter().find(|p| p.id == page_id).map(|p| p.updated_at);
        if at.is_some_and(|at| at > draft.edited.peek().0) {
            draft.refresh();
        }
    });

    // A new, empty page: straight to its title.
    use_effect(move || {
        if can_edit && title.peek().is_empty() && draft.text.shown.peek().is_empty() {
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
    let mut to_trash = move |()| {
        if busy() {
            return;
        }
        busy.set(true);
        draft.text.set_closed(true);
        spawn(async move {
            if let Err(err) = trash(ctx, page_id, Some(page_id)).await {
                draft.text.set_closed(false);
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
    let shown_title =
        if current_title.trim().is_empty() { "Untitled".to_owned() } else { current_title.trim().to_owned() };
    let board_name = ctx.board.read().name.clone();
    let (edited_at, edited_by) = draft.edited.read().clone();
    let byline = match &edited_by {
        Some(user) => format!("Edited {} by {}", when_edited(&ago(edited_at)), user.display_name()),
        None => format!("Edited {}", when_edited(&ago(edited_at))),
    };
    let status = match &*draft.text.state.read() {
        _ if !can_edit => String::new(),
        SyncState::Idle | SyncState::Opening(None) => String::new(),
        SyncState::Opening(Some(err)) => format!("Couldn't open this page for editing: {err}. Trying again…"),
        SyncState::Saving => "Saving…".to_owned(),
        SyncState::Saved => "Saved".to_owned(),
        SyncState::Updated => "Updated with others' changes".to_owned(),
        SyncState::Offline => "Not connected: your changes are saved on this device, and go when it's back".to_owned(),
        SyncState::Failed(err) => format!("Couldn't save: {err}"),
    };
    let failed =
        matches!(*draft.text.state.read(), SyncState::Failed(_) | SyncState::Opening(Some(_)) | SyncState::Offline);
    let ready = (draft.text.ready)();
    let source = draft.text.shown.read().clone();
    let mid = trail.len().saturating_sub(1);

    // What's typed is saved before it's exported.
    let flush_draft = Callback::new(move |_| Box::pin(draft.flush()) as Pin<Box<dyn Future<Output = ()>>>);

    rsx! {
        document::Title { "{shown_title} · {board_name} · SandHouse" }
        PaneHeader {
            actions: rsx! {
                if home {
                    WikiSearch { space: space_id, at: ReadAt::Board(board), place: SearchPlace::Head }
                }
                // A public wiki's page: how anyone with the link (and search
                // engines) reads it, in a new tab so the editing stays put;
                // in the apps, its link to copy.
                if is_public_wiki {
                    PublicButton { route: Route::PublicWikiPage { space: space_id, page: page_id } }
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
                // Export, history and trash: icons, folded into "⋯" on
                // phones (`wk-wide`, `wk-narrow`).
                PdfButton {
                    class: "wk-icon-button wk-wide",
                    href: board_page_pdf(board, page_id),
                    title: shown_title.clone(),
                    onerror: move |err| error.set(Some(err)),
                    before: Some(flush_draft),
                }
                Link { class: "wk-icon-button wk-wide", to: Route::History { id: board, page: page_id },
                    title: "History",
                    "aria-label": "History",
                    Icon { paths: icon::HISTORY, size: 16 }
                }
                if can_delete {
                    button {
                        class: "wk-icon-button wk-delete wk-wide",
                        r#type: "button",
                        title: "{trash_label(below)}",
                        "aria-label": "{trash_label(below)}",
                        disabled: busy(),
                        onclick: move |_| to_trash(()),
                        Icon { paths: icon::TRASH, size: 16 }
                    }
                }
                Dropdown {
                    id: "page-more-{page_id}",
                    class: "wk-icon-button wk-narrow",
                    label: "More",
                    align_end: true,
                    trigger: rsx! { Icon { paths: icon::DOTS, size: 16 } },
                    PdfMenuItem {
                        href: board_page_pdf(board, page_id),
                        title: shown_title.clone(),
                        onerror: move |err| error.set(Some(err)),
                        before: Some(flush_draft),
                    }
                    DropdownLink { to: Route::History { id: board, page: page_id },
                        Icon { paths: icon::HISTORY, size: 16 }
                        "History"
                    }
                    if can_delete && !busy() {
                        DropdownAction { danger: true, onclick: to_trash,
                            Icon { paths: icon::TRASH, size: 16 }
                            "{trash_label(below)}"
                        }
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
                        if let Some(emoji) = &ancestor.emoji {
                            span { class: "space-emoji", "aria-hidden": "true", "{emoji}" }
                        }
                        span { class: "wk-crumb-label", "{ancestor.display_title()}" }
                    }
                }
            }
            span { class: "wk-sep", "aria-hidden": "true", "›" }
            span { class: "wk-crumb wk-crumb-here", "aria-current": "page",
                if let Some(emoji) = emoji() {
                    span { class: "space-emoji", "aria-hidden": "true", "{emoji}" }
                }
                span { class: "wk-crumb-label", "{shown_title}" }
            }
        }

        div { class: "bw-scroll",
            article { class: "wk-doc", onkeydown: shortcuts,
                if home {
                    WikiSearch { space: space_id, at: ReadAt::Board(board), place: SearchPlace::Top }
                }
                // Its icon, Notion style: big above the title, to click and
                // change; without one, "Add icon" shows on hover.
                match (emoji(), can_edit) {
                    (Some(emoji), true) => rsx! {
                        button {
                            class: "wk-emoji",
                            r#type: "button",
                            title: "Change icon",
                            "aria-label": "Change icon",
                            "popovertarget": ICON_DIALOG,
                            "{emoji}"
                        }
                    },
                    (Some(emoji), false) => rsx! {
                        div { class: "wk-emoji wk-emoji-static", "aria-hidden": "true", "{emoji}" }
                    },
                    (None, true) => rsx! {
                        div { class: "wk-icon-row",
                            button { class: "wk-text-button wk-add-icon", r#type: "button", "popovertarget": ICON_DIALOG,
                                Icon { paths: icon::SMILE, size: 14 }
                                "Add icon"
                            }
                        }
                    },
                    (None, false) => rsx! {},
                }
                if can_edit {
                    PopoverDialog { id: ICON_DIALOG, class: "space-dialog", title: "Page icon",
                        div { class: "form space-form",
                            EmojiPicker { current: emoji(), reset: "Remove icon", onpick: pick_emoji }
                        }
                    }
                }
                // A textarea, so a long title wraps onto more lines instead
                // of running off the side; one line of text all the same.
                textarea {
                    id: TITLE_ID,
                    class: "wk-title",
                    rows: "1",
                    value: "{title}",
                    placeholder: "Untitled",
                    maxlength: Page::MAX_TITLE as i64,
                    readonly: !can_edit,
                    "aria-label": "Title",
                    onmounted: move |_| grow(TITLE_ID),
                    oninput: move |event| {
                        // No line breaks in a title, even pasted ones.
                        draft.typed_title(event.value().replace(['\r', '\n'], " "));
                        grow(TITLE_ID);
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
                    if is_template {
                        span { class: "wk-template-badge",
                            title: "New pages can be made from this one: its space's or a page's ⋯ menu, New page from template",
                            Icon { paths: icon::TEMPLATE, size: 12 }
                            "Template"
                        }
                    }
                    if let Some(limit) = limit {
                        button {
                            class: "wk-template-badge wk-limit-badge",
                            r#type: "button",
                            title: "Fewer people see this page than what it's in: change who",
                            disabled: !can_limit,
                            onclick: move |_| {
                                if let Some(summary) = summary.clone() {
                                    super::visibility::open_page(ctx, summary);
                                }
                            },
                            Icon { paths: icon::LOCK, size: 12 }
                            "{limit.label()}"
                        }
                    }
                    span { class: "wk-byline", "{byline}" }
                    span { class: if failed { "wk-status wk-status-failed" } else { "wk-status" }, role: "status", "{status}" }
                }

                div { class: "wk-body",
                    LiveEditor {
                        id: BODY_ID,
                        source,
                        // Read only until its document's loaded.
                        editable: can_edit && ready,
                        wiki_links: is_wiki.then(|| links.clone()),
                        empty: "Nothing's been written here yet.",
                        start: to_body,
                        on_change: move |text: String| draft.text.typed(text),
                        on_leave: move |_| draft.text.push(),
                        on_shown: move |text: String| draft.text.took(text),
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
                                        PageIcon { emoji: child.emoji.clone() }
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
            emoji: None,
            is_template: false,
            limit: None,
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
