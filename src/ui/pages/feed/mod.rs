//! `/discover`: open posts, or people (`?view=people`, `people.rs`), with
//! search and the kinds in a bar under the top bar; the Discover half of
//! the app (see `ui::shell`). No landing page: someone new arrives here, in
//! the middle of what people want to do. Signed in and unfiltered, posts
//! open on what's picked for you (see `PostList`), which what you told
//! `/welcome` feeds; people, on who's nearest you.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

mod memory;
mod people;
mod query;

pub(crate) use memory::{SavedFeed, provide_feed_memory, use_feed_memory};
use people::PeopleList;
pub use query::{FeedQuery, FeedView};

use crate::{
    api::{self, posts::PAGE_SIZE},
    models::{
        event::{EventInput, EventKind, Surface},
        post::{Post, PostKind},
    },
    ui::{
        Route,
        components::{
            Footer, PostCard, SearchBox, TopBar,
            icon::{self, Icon},
        },
        history,
    },
};

#[component]
pub fn Feed(query: FeedQuery) -> Element {
    let people = query.view == FeedView::People;

    rsx! {
        TopBar {}
        DiscoverBar { query: query.clone() }
        main { class: if people { "feed feed-people" } else { "feed" },
            // Keyed on the query, so a new search starts from a fresh first
            // page instead of appending to the old one. Dioxus only looks
            // at keys among a list's items, hence the lists of one; a key on
            // a lone component is ignored, and the old results would stay.
            if people {
                for query in [query.clone()] {
                    PeopleList { key: "{query}", query }
                }
            } else {
                for query in [query.clone()] {
                    PostList { key: "{query}", query }
                }
            }
        }
        Footer {}
    }
}

/// Under the top bar: Posts or People, search, and the kinds.
#[component]
fn DiscoverBar(query: FeedQuery) -> Element {
    rsx! {
        div { class: "discover-bar",
            div { class: "discover-bar-inner",
                div { class: "discover-row",
                    nav { class: "view-toggle", "aria-label": "Show",
                        ViewButton { query: query.clone(), view: FeedView::Posts, icon: icon::POSTS, label: "Posts" }
                        ViewButton { query: query.clone(), view: FeedView::People, icon: icon::PEOPLE, label: "People" }
                    }
                    // Keyed so it shows the new text after navigating, say
                    // on "Clear". In a list of one, since Dioxus ignores the
                    // key of a lone component.
                    for query in [query.clone()] {
                        SearchBox { key: "{query.view:?}-{query.text}", query }
                    }
                }
                Filters { query }
            }
        }
    }
}

/// One half of the Posts | People switch: an icon, named on hover.
#[component]
fn ViewButton(query: FeedQuery, view: FeedView, icon: &'static [&'static str], label: &'static str) -> Element {
    let on = query.view == view;
    rsx! {
        Link {
            class: if on { "view-button view-button-on" } else { "view-button" },
            // Link marks the current one with aria-current="page" itself.
            to: Route::Feed { query: query.with_view(view) },
            title: label,
            "aria-label": label,
            Icon { paths: icon, size: 18 }
        }
    }
}

/// The kinds, as chips, and Clear once anything's narrowed.
#[component]
fn Filters(query: FeedQuery) -> Element {
    let label = if query.view == FeedView::People { "Filter people" } else { "Filter posts" };
    rsx! {
        nav { class: "filters", "aria-label": label,
            ul { class: "chips",
                li {
                    Chip {
                        to: query.with_kind(None),
                        active: query.kind.is_none(),
                        label: "Everything",
                    }
                }
                for kind in PostKind::OFFERED {
                    li { key: "{kind.slug()}",
                        Chip {
                            to: query.with_kind(Some(kind)),
                            active: query.kind == Some(kind),
                            label: kind.label(),
                        }
                    }
                }
                if query.is_filtered() {
                    li {
                        Link { class: "chip chip-clear", to: Route::Feed { query: FeedQuery { view: query.view, ..Default::default() } },
                            "Clear"
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn Chip(to: FeedQuery, active: bool, label: &'static str) -> Element {
    rsx! {
        Link {
            class: if active { "chip chip-active" } else { "chip" },
            to: Route::Feed { query: to },
            "{label}"
        }
    }
}

/// The posts, a page at a time. Unfiltered, the first page is picked for
/// you (`api::posts::recommended_posts`); when it's ranked rather than the
/// newest few, "Show more" starts again from the newest, skipping what's
/// already shown.
///
/// Coming back with Back puts the feed back as you left it (see `memory`);
/// anything else loads it fresh.
#[component]
fn PostList(query: FeedQuery) -> Element {
    let memory = use_feed_memory();
    // Only ever kept in the browser, so server rendering always goes fresh.
    let kept = use_hook(|| memory.kept(&query));
    let mut restore = use_signal(|| if kept.is_some() { Restore::Checking } else { Restore::Fresh });
    use_future(move || async move {
        if restore() == Restore::Checking {
            restore.set(match history::returned_to().await {
                Some(y) => Restore::To(y),
                None => Restore::Fresh,
            });
        }
    });

    match (restore(), kept) {
        // A moment, while the browser says how we got here.
        (Restore::Checking, _) => rsx! {},
        (Restore::To(y), Some(kept)) => rsx! { Posts { initial: kept, scroll_to: y } },
        _ => rsx! { FreshPosts { query } },
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Restore {
    Checking,
    /// Back: the kept feed, scrolled to `y`.
    To(f64),
    Fresh,
}

/// Loads the first page, then shows it.
#[component]
fn FreshPosts(query: FeedQuery) -> Element {
    let memory = use_feed_memory();
    let first = {
        let query = query.clone();
        use_server_future(move || fetch_first(query.clone()))?
    };
    // Straight after posting, the new post goes on top.
    let just_posted = use_hook(|| memory.just_posted());
    use_effect(move || memory.shown_just_posted());

    let (mut first, ranked) = match &*first.read() {
        None => return rsx! { p { class: "feed-note", "Loading…" } },
        Some(Err(err)) => return rsx! { p { class: "feed-note feed-error", "Couldn't load posts: {err}" } },
        Some(Ok(page)) => page.clone(),
    };
    if let Some(post) = just_posted.filter(|_| !query.is_filtered()) {
        first.retain(|other| other.id != post.id);
        first.insert(0, post);
    }

    if first.is_empty() {
        return rsx! {
            div { class: "feed-empty",
                p { "Nobody's posted that yet." }
                if query.is_filtered() {
                    Link { to: Route::Feed { query: FeedQuery::default() }, "Clear search and filters" }
                }
            }
        };
    }
    rsx! {
        Posts {
            initial: SavedFeed { query, first, ranked, more: Vec::new(), cursor: None, exhausted: false },
            scroll_to: None,
        }
    }
}

/// The first page and what "Show more" has added, kept in `memory` as it
/// grows.
#[component]
fn Posts(initial: SavedFeed, scroll_to: Option<f64>) -> Element {
    let memory = use_feed_memory();
    let SavedFeed { query, first, ranked, .. } = initial.clone();
    // Pages after the first, fetched in the browser by "Show more".
    let mut more = use_signal(|| initial.more.clone());
    // Where the next newest-first page starts: the oldest post of the last
    // one fetched. `None` until "Show more" has fetched one.
    let mut cursor = use_signal(|| initial.cursor);
    let mut exhausted = use_signal(|| initial.exhausted);
    let mut loading = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    {
        let (query, first) = (query.clone(), first.clone());
        use_effect(move || {
            memory.keep(SavedFeed {
                query: query.clone(),
                first: first.clone(),
                ranked,
                more: more(),
                cursor: cursor(),
                exhausted: exhausted(),
            });
        });
    }
    use_effect(move || {
        if let Some(y) = scroll_to {
            history::scroll_to(y);
        }
    });

    // A search comes back as one page, best match first: there's no "next"
    // after a ranking. A ranked first page can be short and still have the
    // whole feed after it.
    let searching = !query.text.trim().is_empty();
    let surface = if searching {
        Surface::Search
    } else if ranked {
        Surface::Recommended
    } else {
        Surface::Feed
    };
    let has_more = !searching && (ranked || first.len() as i64 == PAGE_SIZE) && !exhausted();
    // Ranked, the feed proper hasn't started yet. Otherwise it's the newest
    // page, though maybe reordered (picked kinds first), hence the oldest
    // rather than the last.
    let first_cursor = if ranked { None } else { first.iter().map(|post| post.created_at).min() };
    let first_ids: Vec<Uuid> = first.iter().map(|post| post.id).collect();
    let show_more = {
        let query = query.clone();
        move |_| {
            let query = query.clone();
            let mut shown: HashSet<Uuid> = first_ids.iter().copied().collect();
            shown.extend(more.read().iter().map(|post| post.id));
            loading.set(true);
            spawn(async move {
                let mut before = cursor().or(first_cursor);
                // Pages can be all posts already shown at the top; keep going
                // until something's new or the feed runs out.
                loop {
                    let page = match fetch_page(query.clone(), before).await {
                        Ok(page) => page,
                        Err(err) => {
                            error.set(Some(err));
                            break;
                        }
                    };
                    error.set(None);
                    let done = (page.len() as i64) < PAGE_SIZE;
                    if done {
                        exhausted.set(true);
                    }
                    if let Some(last) = page.last() {
                        before = Some(last.created_at);
                        cursor.set(before);
                    }
                    let fresh: Vec<Post> = page.into_iter().filter(|post| !shown.contains(&post.id)).collect();
                    if fresh.is_empty() && !done {
                        continue;
                    }
                    let shown_before = shown.len();
                    report_shown(fresh.iter().map(|post| post.id), Surface::Feed, shown_before);
                    more.write().extend(fresh);
                    break;
                }
                loading.set(false);
            });
        }
    };

    let first_len = first.len();
    rsx! {
        // Already reported the first time round.
        if scroll_to.is_none() {
            ReportShown { ids: first.iter().map(|post| post.id).collect::<Vec<_>>(), surface }
        }
        div { class: "posts",
            for (i, post) in first.iter().enumerate() {
                PostCard { key: "{post.id}", post: post.clone(), surface, position: i }
            }
            for (i, post) in more.read().iter().enumerate() {
                PostCard { key: "{post.id}", post: post.clone(), surface: Surface::Feed, position: first_len + i }
            }
        }
        if let Some(err) = error() {
            p { class: "feed-note feed-error", "Couldn't load more: {err}" }
        }
        if has_more {
            button {
                class: "button button-ghost feed-more",
                disabled: loading(),
                onclick: show_more,
                if loading() { "Loading…" } else { "Show more" }
            }
        }
    }
}

/// The first page, and whether it's ranked (see `PostList`).
async fn fetch_first(query: FeedQuery) -> Result<(Vec<Post>, bool), String> {
    if query.is_filtered() {
        return fetch_page(query, None).await.map(|posts| (posts, false));
    }
    let page = api::posts::recommended_posts().await.map_err(|err| err.to_string())?;
    Ok((page.posts, page.ranked))
}

async fn fetch_page(query: FeedQuery, before: Option<DateTime<Utc>>) -> Result<Vec<Post>, String> {
    let text = Some(query.text.trim().to_owned()).filter(|t| !t.is_empty());
    api::posts::list_posts(query.kind, text, None, before)
        .await
        .map_err(|err| err.to_string())
}

/// Reports the first page as shown. Effects only run in the browser, once
/// the page is on screen, never during server rendering.
#[component]
fn ReportShown(ids: Vec<Uuid>, surface: Surface) -> Element {
    use_effect(move || report_shown(ids.iter().copied(), surface, 0));
    rsx! {}
}

/// Tells the server which posts were shown where (for recommendations to
/// learn from), numbering them from `offset`. Fire and forget: losing a
/// batch only loses a little history. Signed out, the server ignores it.
fn report_shown(ids: impl Iterator<Item = Uuid>, surface: Surface, offset: usize) {
    let events: Vec<EventInput> = ids
        .enumerate()
        .map(|(i, id)| EventInput {
            kind: EventKind::Impression,
            post_id: Some(id),
            subject_id: None,
            surface,
            position: i16::try_from(offset + i).ok(),
        })
        .collect();
    if events.is_empty() {
        return;
    }
    spawn(async move {
        let _ = api::events::log_events(events).await;
    });
}
