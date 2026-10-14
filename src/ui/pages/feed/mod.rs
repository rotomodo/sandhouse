//! `/discover`: a feed of open posts with search and filters, the Discover
//! half of the app (see `ui::shell`). No landing page: someone new arrives
//! here, in the middle of what people want to do.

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

#[component]
fn PostList(query: FeedQuery) -> Element {
    let first = {
        let query = query.clone();
        use_server_future(move || fetch_page(query.clone(), None))?
    };
    // Pages after the first, fetched in the browser by "Show more".
    let mut more = use_signal(Vec::<Post>::new);
    let mut exhausted = use_signal(|| false);
    let mut loading = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    let first = match &*first.read() {
        None => return rsx! { p { class: "feed-note", "Loading…" } },
        Some(Err(err)) => return rsx! { p { class: "feed-note feed-error", "Couldn't load posts: {err}" } },
        Some(Ok(posts)) => posts.clone(),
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
    // after a ranking.
    let searching = !query.text.trim().is_empty();
    let surface = if searching { Surface::Search } else { Surface::Feed };
    let has_more = !searching && first.len() as i64 == PAGE_SIZE && !exhausted();
    let first_cursor = first.last().map(|post| post.created_at);
    let first_ids: Vec<Uuid> = first.iter().map(|post| post.id).collect();
    let first_len = first.len();
    let show_more = move |_| {
        let cursor = more.read().last().map(|post| post.created_at).or(first_cursor);
        let query = query.clone();
        loading.set(true);
        spawn(async move {
            match fetch_page(query, cursor).await {
                Ok(page) => {
                    if (page.len() as i64) < PAGE_SIZE {
                        exhausted.set(true);
                    }
                    let shown_before = first_len + more.read().len();
                    report_shown(page.iter().map(|post| post.id), surface, shown_before);
                    more.write().extend(page);
                    error.set(None);
                }
                Err(err) => error.set(Some(err)),
            }
            loading.set(false);
        });
    };

    rsx! {
        ReportShown { ids: first_ids, surface }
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
