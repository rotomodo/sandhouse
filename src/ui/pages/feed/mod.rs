//! `/discover`: a feed of open posts with search and filters, the Discover
//! half of the app (see `ui::shell`). No landing page: someone new arrives
//! here, in the middle of what people want to do. Signed in and unfiltered,
//! it opens on what's picked for you (see `PostList`), which what you told
//! `/welcome` feeds.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

mod query;
mod side;

pub use query::FeedQuery;
use side::SidePanel;

use crate::{
    api::{self, posts::PAGE_SIZE},
    models::{
        event::{EventInput, EventKind, Surface},
        post::{Post, PostKind},
    },
    ui::{
        Route,
        components::{Footer, PostCard, TopBar},
    },
};

#[component]
pub fn Feed(query: FeedQuery) -> Element {
    // Only the wide layout shows the side panel; it starts open on every
    // visit.
    let side_open = use_signal(|| true);

    rsx! {
        TopBar { query: query.clone() }
        // The side panel is fixed to the window's edge (see feed.css), so the
        // feed stays centered either way; the class only folds the panel.
        div { class: if side_open() { "feed-layout" } else { "feed-layout feed-layout-collapsed" },
            main { class: "feed",
                Filters { query: query.clone() }
                // Keyed on the query, so a new search starts from a fresh
                // first page instead of appending to the old one. Dioxus
                // only looks at keys among a list's items, hence the list of
                // one; a key on a lone component is ignored, and the old
                // results would stay.
                for query in [query.clone()] {
                    PostList { key: "{query}", query }
                }
            }
            Footer {}
            SidePanel { query, open: side_open }
        }
    }
}

/// The kind chips above the feed, for screens too narrow for the side panel.
#[component]
fn Filters(query: FeedQuery) -> Element {
    rsx! {
        nav { class: "filters", "aria-label": "Filter posts",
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
#[component]
fn PostList(query: FeedQuery) -> Element {
    let first = {
        let query = query.clone();
        use_server_future(move || fetch_first(query.clone()))?
    };
    // Pages after the first, fetched in the browser by "Show more".
    let mut more = use_signal(Vec::<Post>::new);
    // Where the next newest-first page starts: the oldest post of the last
    // one fetched. `None` until "Show more" has fetched one.
    let mut cursor = use_signal(|| None::<DateTime<Utc>>);
    let mut exhausted = use_signal(|| false);
    let mut loading = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    let (first, ranked) = match &*first.read() {
        None => return rsx! { p { class: "feed-note", "Loading…" } },
        Some(Err(err)) => return rsx! { p { class: "feed-note feed-error", "Couldn't load posts: {err}" } },
        Some(Ok(page)) => page.clone(),
    };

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
    let show_more = move |_| {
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
    };

    rsx! {
        ReportShown { ids: first.iter().map(|post| post.id).collect::<Vec<_>>(), surface }
        div { class: "posts",
            for post in first.iter().chain(more.read().iter()) {
                PostCard { key: "{post.id}", post: post.clone() }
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
