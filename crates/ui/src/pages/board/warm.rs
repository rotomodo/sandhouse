//! What a link on the board opens, fetched as the pointer rests on it (or
//! presses it, on a touch screen): the page then opens on it, rather than
//! on a wait. One listener for every link in the app (`WARM_JS`), so the
//! side panel, lists, search results and links in a page's text all do it
//! alike; which link leads where, and what that needs, is `Warm::of`, from
//! the router's own `Route`. What's fetched goes where the screen looks for
//! it first: the device's documents (`DeviceDocs::warm`), or what's kept
//! (`cache`), which the screen then shows at once and fetches again behind.

use std::{collections::HashSet, future::Future};

use dioxus::prelude::*;
use uuid::Uuid;

use super::ctx::{BoardCtx, use_board};
use crate::{
    Route,
    cache::{Cache, Key, Value, use_cache},
    device_docs::DeviceDocs,
};
use models::board::Permission;

/// How long the pointer rests on a link before it's fetched, in
/// milliseconds: a pointer passing over a list doesn't fetch it all.
const REST_MS: u32 = 60;

/// Sends Rust each link the pointer rests on (or presses), as its path. One
/// listener for the page, installed once; a second install (a board opened
/// after another) only points it at the newest channel, as `swipes.js` does.
const WARM_JS: &str = r#"
const [rest] = await dioxus.recv();
window.shWarmSend = (path) => { try { dioxus.send(path); } catch (_) {} };
if (!window.shWarm) {
  window.shWarm = true;
  let timer = null;
  let last = null;
  const pathOf = (event) => {
    const link = event.target.closest && event.target.closest("a[href]");
    if (!link || link.target || link.origin !== location.origin) return null;
    return link.pathname + link.search;
  };
  const send = (path) => {
    if (path === last) return;
    last = path;
    window.shWarmSend(path);
  };
  addEventListener("mouseover", (event) => {
    clearTimeout(timer);
    const path = pathOf(event);
    if (path) timer = setTimeout(() => send(path), rest);
  }, { passive: true });
  addEventListener("pointerdown", (event) => {
    const path = pathOf(event);
    if (path) send(path);
  }, { capture: true, passive: true });
}
await new Promise(() => {});
"#;

/// What a route on this board needs that can be fetched ahead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Warm {
    /// A document: a page, diagram, deck, quiz, presentation or LaTeX
    /// document.
    Doc(Uuid),
    /// A wiki page as its reader shows it, for those who can't edit it.
    WikiPage(Uuid),
    /// A text channel's newest messages (`api::chats::peek_chat`, which
    /// leaves it unread).
    Channel(Uuid),
    /// A work item's page.
    WorkItem(i32),
}

impl Warm {
    /// What `route` needs, if it's on `board` and needs anything; a wiki
    /// page by whether you can edit it (`can_edit`, of the page), as
    /// `WikiPageReader` decides.
    fn of(route: &Route, board: Uuid, can_edit: impl FnOnce(Uuid) -> bool) -> Option<Warm> {
        let (on, warm) = match *route {
            Route::PageView { id, page } => (id, Warm::Doc(page)),
            Route::DiagramPage { id, diagram } => (id, Warm::Doc(diagram)),
            Route::SketchPage { id, sketch } => (id, Warm::Doc(sketch)),
            Route::DeckPage { id, deck } => (id, Warm::Doc(deck)),
            Route::QuizPage { id, quiz, .. } => (id, Warm::Doc(quiz)),
            Route::PresentationPage { id, presentation } => (id, Warm::Doc(presentation)),
            Route::LatexDocPage { id, doc } => (id, Warm::Doc(doc)),
            Route::WikiReader { id, page } => (id, if can_edit(page) { Warm::Doc(page) } else { Warm::WikiPage(page) }),
            Route::TextChannel { id, channel } => (id, Warm::Channel(channel)),
            Route::WorkItemPage { id, number } => (id, Warm::WorkItem(number)),
            _ => return None,
        };
        (on == board).then_some(warm)
    }
}

/// Fetches what links on this board lead to as the pointer rests on them
/// (see the module). The board's frame calls it once.
pub(super) fn use_warm_links() {
    let ctx = use_board();
    let cache = use_cache();
    let docs = ctx.docs;
    // What's being fetched for what's kept, so a link pointed at twice
    // isn't fetched twice at once.
    let fetching = use_hook(|| CopyValue::new(HashSet::<Key>::new()));
    use_hook(move || {
        spawn(async move {
            let mut links = document::eval(WARM_JS);
            if links.send((REST_MS,)).is_err() {
                return;
            }
            while let Ok(path) = links.recv::<String>().await {
                if let Ok(route) = path.parse::<Route>() {
                    warm(ctx, cache, docs, fetching, &route);
                }
            }
        });
    });
}

fn warm(ctx: BoardCtx, cache: Cache, docs: DeviceDocs, fetching: CopyValue<HashSet<Key>>, route: &Route) {
    let board = ctx.id();
    let can_edit = |page: Uuid| docs.meta(board, page).is_some_and(|meta| ctx.can_in(meta.space, Permission::Edit));
    let Some(warm) = Warm::of(route, board, can_edit) else { return };
    match warm {
        Warm::Doc(id) => docs.warm(board, id),
        Warm::WikiPage(page) => keep(cache, fetching, Key::WikiPage(page), api::pages::wiki_page(board, page)),
        Warm::Channel(channel) => keep(cache, fetching, Key::Channel(channel), api::chats::peek_chat(channel)),
        Warm::WorkItem(number) => keep(cache, fetching, Key::WorkItem(board, number), async move {
            api::work_items::open_work_item(board, number).await.map(Some)
        }),
    }
}

/// Keeps what `fetch` brings under `key`, unless something's kept there
/// already (or comes meanwhile: the screen's own is newer) or it's being
/// fetched. A failure keeps nothing: the screen fetches it itself.
fn keep<T: Value, E>(
    cache: Cache,
    fetching: CopyValue<HashSet<Key>>,
    key: Key,
    fetch: impl Future<Output = Result<T, E>> + 'static,
) {
    let mut fetching = fetching;
    if cache.has(&key) || !fetching.write().insert(key.clone()) {
        return;
    }
    spawn(async move {
        let fetched = fetch.await;
        fetching.write().remove(&key);
        if let Ok(value) = fetched
            && !cache.has(&key)
        {
            cache.put(key, value);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_on_this_board_say_what_they_need() {
        let board = Uuid::from_u128(1);
        let thing = Uuid::from_u128(2);
        let page = Route::PageView { id: board, page: thing };
        assert_eq!(Warm::of(&page, board, |_| true), Some(Warm::Doc(thing)));
        let other = Route::PageView { id: Uuid::from_u128(3), page: thing };
        assert_eq!(Warm::of(&other, board, |_| true), None, "another board's");
        let wiki = Route::WikiReader { id: board, page: thing };
        assert_eq!(Warm::of(&wiki, board, |_| true), Some(Warm::Doc(thing)));
        assert_eq!(Warm::of(&wiki, board, |_| false), Some(Warm::WikiPage(thing)));
        let item = Route::WorkItemPage { id: board, number: 7 };
        assert_eq!(Warm::of(&item, board, |_| true), Some(Warm::WorkItem(7)));
        assert_eq!(Warm::of(&Route::Trash { id: board }, board, |_| true), None);
    }
}
