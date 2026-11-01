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

use super::{
    PaneHeader, new_page, page_actions::trash, pages_space::when_edited, space::{SpaceIcon, space_route},
    templates::template_source, trash::TrashedView, use_board,
};
use super::page_sync::DocSync;
use models::{
    board::{BoardNav, Permission},
    collab::{Bytes, Pulled},
    gateway::Topic,
    item::{ItemKind, ItemRef},
    page::{Page, PageSummary},
    user::PublicUser,
};
use crate::{
    Route,
    components::{
        EmojiPicker, ErrorLine, LoadError, Loading, NotHere, PageIcon, PdfButton, PopoverDialog, ago, board_page_pdf,
        not_found,
        editor::LiveEditor,
        icon::{self, Icon},
        item_links::{use_link_source, use_links_in},
        pictures::{PictureTarget, use_pictures},
        popover,
    },
    error_text,
    gateway::use_topic,
    keyed,
    shell::use_me,
    sleep,
};

/// How long after the last keystroke typing goes out, in milliseconds.
const PUSH_MS: u32 = 300;
/// And the title, which isn't merged, so waits for a pause.
const TITLE_MS: u32 = 800;
/// How often an open page asks for others' edits when the gateway isn't
/// telling it, in milliseconds.
const CHECK_MS: u32 = 4_000;
/// How long others' edits gather before the page is fetched for who made
/// them.
const REFRESH_MS: u32 = 2_000;
/// How long before trying again when the server can't be reached.
const RETRY_MS: u32 = 5_000;

/// The title's input, and the body's editor.
const TITLE_ID: &str = "wk-title";
const BODY_ID: &str = "wk-body";
/// Where the page's icon is picked.
const ICON_DIALOG: &str = "page-icon-dialog";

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

/// Where saving is at, for the quiet note under the title.
#[derive(Clone, PartialEq)]
enum SaveState {
    Idle,
    /// The page's document is loading, or couldn't be (why), and is being
    /// tried again; it's read only until then.
    Opening(Option<String>),
    Saving,
    Saved,
    /// Others' edits came in.
    Updated,
    /// The server can't be reached: what's typed is kept on the device,
    /// and goes when it can be.
    Offline,
    Failed(String),
}

/// Where the page's unsent edits are kept on the device.
fn kept_key(page: Uuid) -> String {
    format!("sandhouse.page-edits.{page}")
}

/// Edits kept on this device that may not have reached the server.
async fn kept(page: Uuid) -> Option<Vec<u8>> {
    let js = format!("try {{ return localStorage.getItem('{}'); }} catch (e) {{ return null; }}", kept_key(page));
    let text = document::eval(&js).join::<Option<String>>().await.ok().flatten()?;
    Bytes::from_base64(&text).map(|bytes| bytes.0)
}

/// Keeps `unsent` on the device (or, with nothing unsent, forgets it).
fn keep(page: Uuid, unsent: Option<Vec<u8>>) {
    let key = kept_key(page);
    // Base64 and a page id: nothing that needs escaping.
    let js = match unsent {
        Some(edit) => format!("try {{ localStorage.setItem('{key}', '{}'); }} catch (e) {{}}", Bytes(edit).to_base64()),
        None => format!("try {{ localStorage.removeItem('{key}'); }} catch (e) {{}}"),
    };
    document::eval(&js);
}

/// The page as you're editing it, and how it stands with the server's.
/// `Copy`, so every handler can hold it.
#[derive(Clone, Copy)]
struct Draft {
    board: Uuid,
    page: Uuid,
    title: Signal<String>,
    /// The title as the server has it (or will, once a rename lands).
    saved_title: Signal<String>,
    /// What the editor's given to show: everything known, which it takes
    /// in once you stop typing in a block.
    shown: Signal<String>,
    /// The page's document: `None` until it's loaded.
    sync: Signal<Option<DocSync>>,
    /// Whether it's loaded, read on its own so typing doesn't re-render
    /// the page.
    ready: Signal<bool>,
    state: Signal<SaveState>,
    /// Counts keystrokes in the body, and in the title, so a delayed send
    /// can tell it's been overtaken.
    edits: Signal<u64>,
    title_edits: Signal<u64>,
    /// A pull is on its way; and a send is waiting to try again.
    pulling: Signal<bool>,
    retrying: Signal<bool>,
    /// A fetch of the page (for its byline and title) is coming.
    refreshing: Signal<bool>,
    /// When it was last edited, and by whom.
    edited: Signal<(DateTime<Utc>, Option<PublicUser>)>,
    /// Set once it's deleted, so nothing tries to save it again.
    deleted: Signal<bool>,
    nav: Signal<BoardNav>,
    /// Who's typing here, for the byline after a save.
    me: Signal<Option<PublicUser>>,
}

impl Draft {
    fn set_state(self, next: SaveState) {
        let mut state = self.state;
        if *state.peek() != next {
            state.set(next);
        }
    }

    /// Shows what the document reads now.
    fn show(self) {
        let mut shown = self.shown;
        let Some(text) = self.sync.peek().as_ref().map(DocSync::text) else {
            return;
        };
        if *shown.peek() != text {
            shown.set(text);
        }
    }

    /// Opens the page's document: the server's, with anything kept on
    /// this device that may not have reached it, which goes out again.
    /// Tries until it can.
    async fn load(self) {
        let (mut sync, mut ready) = (self.sync, self.ready);
        let unsent = kept(self.page).await;
        loop {
            let opened = match api::page_docs::open_page_doc(self.board, self.page).await {
                Ok(doc) => DocSync::open(&doc.state.0, doc.head, unsent.as_deref()).map_err(|err| err.to_string()),
                Err(err) if err.status.is_client_error() => {
                    return self.set_state(SaveState::Failed(error_text(&err)));
                }
                Err(err) => Err(error_text(&err)),
            };
            match opened {
                Ok(opened) => {
                    let unsaved = opened.unsaved();
                    sync.set(Some(opened));
                    ready.set(true);
                    self.set_state(SaveState::Idle);
                    self.show();
                    if unsaved {
                        self.push();
                    } else {
                        keep(self.page, None);
                    }
                    return;
                }
                Err(err) => self.set_state(SaveState::Opening(Some(err))),
            }
            sleep(RETRY_MS).await;
            if *self.deleted.peek() {
                return;
            }
        }
    }

    /// Starts over from the server's document, dropping what it wouldn't
    /// take.
    fn reopen(self) {
        let (mut sync, mut ready) = (self.sync, self.ready);
        sync.set(None);
        ready.set(false);
        keep(self.page, None);
        spawn(async move { self.load().await });
    }

    /// The editor sent what it has now: made into edits, which go out once
    /// typing pauses.
    fn typed_body(self, text: String) {
        let mut sync = self.sync;
        let changed = sync.write().as_mut().is_some_and(|sync| sync.typed(&text));
        if !changed {
            return;
        }
        self.show();
        keep(self.page, sync.peek().as_ref().and_then(DocSync::unsent));
        let mut edits = self.edits;
        edits += 1;
        let seen = *edits.peek();
        spawn(async move {
            sleep(PUSH_MS).await;
            if *edits.peek() == seen {
                self.push();
            }
        });
    }

    /// The editor took in what it was given.
    fn took(self, text: String) {
        let mut sync = self.sync;
        let unsaved = sync.write().as_mut().is_some_and(|sync| {
            sync.shown(&text);
            sync.unsaved()
        });
        if unsaved {
            self.push();
        }
    }

    /// Sends what hasn't gone yet, unless something's on its way already
    /// (it goes once that's back).
    fn push(self) {
        let (mut sync, mut retrying) = (self.sync, self.retrying);
        if *self.deleted.peek() {
            return;
        }
        // Too long to keep: held here until it's cut, rather than refused.
        let too_long = sync.peek().as_ref().is_some_and(|sync| sync.text().chars().count() > Page::MAX_BODY);
        if too_long {
            return self.set_state(SaveState::Failed(format!("pages are at most {} characters", Page::MAX_BODY)));
        }
        let Some(edit) = sync.write().as_mut().and_then(DocSync::next_send) else {
            return;
        };
        self.set_state(SaveState::Saving);
        spawn(async move {
            let result = api::page_docs::push_page_doc(self.board, self.page, Bytes(edit)).await;
            // Started over meanwhile: this was the old document's.
            if sync.peek().is_none() {
                return;
            }
            match result {
                Ok(pushed) => {
                    let unsaved = sync.write().as_mut().is_some_and(|sync| {
                        sync.sent();
                        sync.unsaved()
                    });
                    keep(self.page, sync.peek().as_ref().and_then(DocSync::unsent));
                    let mut edited = self.edited;
                    edited.set((pushed.updated_at, self.me.peek().clone()));
                    patch_nav(self.nav, self.page, None, pushed.updated_at);
                    if unsaved {
                        self.push();
                    } else {
                        self.set_state(SaveState::Saved);
                    }
                }
                // Not an edit it'll take: start over from the server's.
                Err(err) if err.status == StatusCode::BAD_REQUEST => {
                    if let Some(sync) = sync.write().as_mut() {
                        sync.refused();
                    }
                    self.set_state(SaveState::Failed(format!(
                        "{}. This is the page as it's saved now",
                        error_text(&err)
                    )));
                    self.reopen();
                }
                // Gone, or no longer yours to edit.
                Err(err) if err.status.is_client_error() => {
                    if let Some(sync) = sync.write().as_mut() {
                        sync.not_sent();
                    }
                    self.set_state(SaveState::Failed(error_text(&err)));
                }
                // Can't reach the server: kept, and tried again.
                Err(_) => {
                    if let Some(sync) = sync.write().as_mut() {
                        sync.not_sent();
                    }
                    self.set_state(SaveState::Offline);
                    if !*retrying.peek() {
                        retrying.set(true);
                        spawn(async move {
                            sleep(RETRY_MS).await;
                            retrying.set(false);
                            self.push();
                        });
                    }
                }
            }
        });
    }

    /// Takes in what's new on the server.
    async fn pull(self) {
        let (sync, mut pulling) = (self.sync, self.pulling);
        if *self.deleted.peek() || *pulling.peek() {
            return;
        }
        let Some(since) = sync.peek().as_ref().map(DocSync::head) else {
            return;
        };
        pulling.set(true);
        let pulled = api::page_docs::pull_page_doc(self.board, self.page, since).await;
        pulling.set(false);
        if let Ok(pulled) = pulled {
            self.heard(pulled);
        }
    }

    /// Others' edits (or our own, coming back).
    fn heard(self, pulled: Pulled) {
        let mut sync = self.sync;
        let Some(heard) = sync.write().as_mut().map(|sync| sync.heard(pulled)) else {
            return;
        };
        match heard {
            Ok(true) => {
                self.show();
                if !matches!(*self.state.peek(), SaveState::Saving | SaveState::Failed(_) | SaveState::Offline) {
                    self.set_state(SaveState::Updated);
                }
                // Who it was, and any new title.
                self.refresh();
            }
            Ok(false) => {}
            // Edits that don't fit what's here, which shouldn't happen.
            Err(_) => {
                let unsent = sync.peek().as_ref().and_then(DocSync::unsent);
                // What's typed is kept, to go with the server's document.
                keep(self.page, unsent);
                let (mut sync, mut ready) = (self.sync, self.ready);
                sync.set(None);
                ready.set(false);
                spawn(async move { self.load().await });
            }
        }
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
        });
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
        if *self.deleted.peek() || title == *saved_title.peek() {
            return;
        }
        if let Err(err) = Page::validate(&title, "") {
            return self.set_state(SaveState::Failed(err));
        }
        let before = saved_title.replace(title.clone());
        spawn(async move {
            match api::pages::rename_page(self.board, self.page, title.clone()).await {
                Ok(()) => {
                    patch_nav(self.nav, self.page, Some(&title), Utc::now());
                    if !matches!(*self.state.peek(), SaveState::Saving | SaveState::Failed(_)) {
                        self.set_state(SaveState::Saved);
                    }
                }
                Err(err) => {
                    if *saved_title.peek() == title {
                        saved_title.set(before);
                    }
                    self.set_state(SaveState::Failed(error_text(&err)));
                }
            }
        });
    }

    /// Ctrl/Cmd+S: everything, now.
    fn save(self) {
        self.push();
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
            if !self.sync.try_peek().is_ok_and(|sync| sync.as_ref().is_some_and(DocSync::unsaved)) {
                break;
            }
            sleep(50).await;
        }
    }

    /// On the way out (to another page, or off the board): sends what
    /// hasn't been confirmed yet, and the title. On the app's root, since
    /// this page's own tasks are cancelled as it goes, a send in flight
    /// with them. Sending one again that did land changes nothing; and
    /// what doesn't land is still kept on the device.
    fn save_on_leave(self) {
        match self.deleted.try_peek() {
            Ok(deleted) if !*deleted => {}
            _ => return,
        }
        let unsent = self.sync.try_peek().ok().and_then(|sync| sync.as_ref().and_then(DocSync::unsent));
        let title = match (self.title.try_peek(), self.saved_title.try_peek()) {
            (Ok(title), Ok(saved)) if title.trim() != saved.as_str() && Page::validate(title.trim(), "").is_ok() => {
                Some(title.trim().to_owned())
            }
            _ => None,
        };
        let (board, page, nav) = (self.board, self.page, self.nav);
        spawn_forever(async move {
            if let Some(edit) = unsent
                && let Ok(pushed) = api::page_docs::push_page_doc(board, page, Bytes(edit)).await
            {
                keep(page, None);
                patch_nav(nav, page, None, pushed.updated_at);
            }
            if let Some(title) = title
                && api::pages::rename_page(board, page, title.clone()).await.is_ok()
            {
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
    let me = use_me().map(PublicUser::from);
    let draft = Draft {
        board,
        page: page_id,
        title: use_signal(|| page.title.clone()),
        saved_title: use_signal(|| page.title.clone()),
        shown: use_signal(|| page.body.clone()),
        sync: use_signal(|| None),
        ready: use_signal(|| false),
        state: use_signal(|| SaveState::Opening(None)),
        edits: use_signal(|| 0),
        title_edits: use_signal(|| 0),
        pulling: use_signal(|| false),
        retrying: use_signal(|| false),
        refreshing: use_signal(|| false),
        edited: use_signal(|| (page.updated_at, page.updated_by.clone())),
        deleted: use_signal(|| false),
        nav: ctx.nav,
        me: use_signal(|| me),
    };
    let title = draft.title;
    // Its links to other things, looked up as its readers see them, and
    // made with `/link`.
    let item_links = use_link_source(board, ItemRef::new(ItemKind::Page, page_id), false);
    use_links_in(item_links, draft.shown.read().clone());
    // Where `/image` keeps its pictures.
    use_pictures(PictureTarget::Page { board, page: page_id });
    // What `/template` offers: the board's templates.
    let templates = template_source(ctx, space_id, page_id);
    use_context_provider(|| templates);
    // Marked as a template (from the ⋯ menu, here or elsewhere).
    let is_template =
        ctx.nav.read().pages.iter().find(|p| p.id == page_id).map_or(page.is_template, |p| p.is_template);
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
    use_effect(move || {
        spawn(async move { draft.load().await });
    });

    // Others' edits: as the gateway says there are some, or every few
    // seconds without it.
    let news = use_topic(Topic::Page(page_id));
    use_future(move || async move {
        loop {
            news.changed(CHECK_MS).await;
            draft.pull().await;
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
        if can_edit && title.peek().is_empty() && draft.shown.peek().is_empty() {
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
        _ if !can_edit => String::new(),
        SaveState::Idle | SaveState::Opening(None) => String::new(),
        SaveState::Opening(Some(err)) => format!("Couldn't open this page for editing: {err}. Trying again…"),
        SaveState::Saving => "Saving…".to_owned(),
        SaveState::Saved => "Saved".to_owned(),
        SaveState::Updated => "Updated with others' changes".to_owned(),
        SaveState::Offline => "Not connected: your changes are saved on this device, and go when it's back".to_owned(),
        SaveState::Failed(err) => format!("Couldn't save: {err}"),
    };
    let failed = matches!(*draft.state.read(), SaveState::Failed(_) | SaveState::Opening(Some(_)) | SaveState::Offline);
    let ready = (draft.ready)();
    let source = draft.shown.read().clone();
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
                input {
                    id: TITLE_ID,
                    class: "wk-title",
                    r#type: "text",
                    value: "{title}",
                    placeholder: "Untitled",
                    maxlength: Page::MAX_TITLE as i64,
                    readonly: !can_edit,
                    "aria-label": "Title",
                    oninput: move |event| draft.typed_title(event.value()),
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
                        on_change: move |text: String| draft.typed_body(text),
                        on_leave: move |_| draft.push(),
                        on_shown: move |text: String| draft.took(text),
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
