//! `/discover`: open posts, Find people (`?view=people`, `people.rs`) or
//! public boards (`?view=boards`, `boards.rs`), with search and a menu of
//! kinds in a bar under the top bar; the Discover half of the app (see
//! `ui::shell`). No landing page: someone new arrives here, in
//! the middle of what people want to do. Posts are newest first, or hot,
//! or picked for you (`PostSort`, see `PostList`), which what you told
//! `/welcome` feeds; people, nearest you first. It's the home page for
//! search engines too (`/` redirects here): each view and kind has its own
//! title, heading and description (`heading.rs`).

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

mod banner;
mod boards;
mod heading;
mod memory;
mod people;
mod query;

use banner::ProfileBanner;
use boards::BoardsList;
pub(crate) use memory::{SavedFeed, provide_feed_memory, use_feed_memory};
use people::PeopleList;
pub use query::{FeedQuery, FeedView};

use crate::{
    Route, address,
    cache::{Key, use_cached, use_refreshed},
    components::{
        Dropdown, DropdownLink, DropdownSeparator, Footer, LoadError, Loading, LoadingBoundary, PageMeta, PostCard,
        SearchBox, StructuredData, TopBar, WebsiteLink,
        icon::{self, Icon},
        use_mutation,
    },
    error_text, history, keyed,
    pages::NewPostButton,
    shell::use_me,
};
use api::{self, posts::PAGE_SIZE};
use models::{
    discovery::PostSort,
    event::{EventInput, EventKind, Surface},
    post::{Post, PostKind},
};

#[component]
pub fn Feed(query: FeedQuery) -> Element {
    // A kind or the people view is a page worth finding; a search or
    // another order of the same posts isn't, so it's left out of results
    // and points at Discover without it.
    let unlisted = !query.text.trim().is_empty() || query.sort != PostSort::default();
    let canonical = FeedQuery { text: String::new(), sort: PostSort::default(), ..query.clone() };
    let heading = heading::heading(&query);
    // Discover, unfiltered, is the home page (`/` redirects here).
    let home = query == FeedQuery::default();
    let signed_in = use_me().is_some();

    rsx! {
        PageMeta {
            title: heading.title,
            description: heading.description,
            path: address(&Route::Feed { query: canonical }),
            noindex: unlisted,
            share: heading.share,
        }
        if home {
            StructuredData {}
        }
        TopBar {}
        DiscoverBar { query: query.clone() }
        main {
            class: match query.view {
                FeedView::Posts => "feed look-glass",
                FeedView::People | FeedView::Boards => "feed feed-wide look-glass",
            },
            header { class: "discover-head",
                h1 { "{heading.h1}" }
                // For newcomers; members know already.
                if home && !signed_in {
                    p {
                        WebsiteLink { to: Route::About {}, "How SandHouse works" }
                        // The feature pages are the website's alone.
                        if !cfg!(feature = "native") {
                            " · "
                            Link { to: Route::Features {}, "What you can do here" }
                        }
                    }
                }
            }
            // Find people says it itself, above the list.
            if query.view == FeedView::Posts {
                ProfileBanner {}
            }
            // Keyed on the query (see `keyed`), so a new search starts from
            // a fresh first page instead of appending to the old one.
            match query.view {
                FeedView::People => keyed(rsx! { PeopleList { key: "{query}", query: query.clone() } }),
                FeedView::Boards => keyed(rsx! { BoardsList { key: "{query}", query: query.clone() } }),
                FeedView::Posts => keyed(rsx! { PostList { key: "{query}", query: query.clone() } }),
            }
        }
        Footer {}
    }
}

/// Under the top bar, in one row: Posts, Find people or Boards, search, on
/// Posts their order, the kind to narrow to (not for boards, which have
/// none), and on Posts a new post. On phones the search drops to a row of its own.
#[component]
fn DiscoverBar(query: FeedQuery) -> Element {
    rsx! {
        div { class: "discover-bar",
            div { class: "discover-bar-inner",
                div { class: "discover-row",
                    nav { class: "view-toggle", "aria-label": "Show",
                        ViewButton { query: query.clone(), view: FeedView::Posts, icon: icon::POSTS, label: "Posts" }
                        ViewButton { query: query.clone(), view: FeedView::People, icon: icon::PEOPLE, label: "People" }
                        ViewButton { query: query.clone(), view: FeedView::Boards, icon: icon::FIND_BOARDS, label: "Boards" }
                    }
                    // Keyed (see `keyed`) so it shows the new text after
                    // navigating, say on "Clear".
                    {keyed(rsx! { SearchBox { key: "{query.view:?}-{query.text}", query: query.clone() } })}
                    if query.view == FeedView::Posts && query.search().is_none() {
                        SortFilter { query: query.clone() }
                    }
                    if query.view.has_kinds() {
                        KindFilter { query: query.clone() }
                    }
                    if query.view == FeedView::Posts {
                        NewPostButton { class: "button button-primary discover-new", title: "New post",
                            Icon { paths: icon::PLUS, size: 16 }
                            span { class: "discover-new-label", "New post" }
                        }
                    }
                }
            }
        }
    }
}

/// One part of the Posts | People | Boards switch: an icon and its name
/// (the name only on hover on phones).
#[component]
fn ViewButton(query: FeedQuery, view: FeedView, icon: &'static [&'static str], label: &'static str) -> Element {
    let on = query.view == view;
    rsx! {
        Link {
            class: if on { "view-button view-button-on" } else { "view-button" },
            // Link marks the current one with aria-current="page" itself.
            to: Route::Feed { query: query.with_view(view) },
            title: label,
            Icon { paths: icon, size: 18 }
            span { class: "view-button-label", "{label}" }
        }
    }
}

/// The kind to narrow to, as a menu of links (`PostKind::OFFERED`, the same
/// list the post form offers), so it works before the wasm has loaded.
#[component]
fn KindFilter(query: FeedQuery) -> Element {
    let what = if query.view == FeedView::Posts { "posts" } else { "people" };
    let current = query.kind.map_or("All kinds", PostKind::label);
    rsx! {
        Dropdown {
            id: "discover-kind",
            class: if query.kind.is_some() { "kind-filter kind-filter-on" } else { "kind-filter" },
            label: format!("Filter {what} by kind: {current}"),
            align_end: true,
            trigger: rsx! {
                span { class: "kind-filter-text", "{current}" }
                Icon { paths: icon::CHEVRON_DOWN, size: 16 }
            },
            DropdownLink { to: Route::Feed { query: query.with_kind(None) }, selected: query.kind.is_none(), label: "All kinds" }
            DropdownSeparator {}
            for kind in PostKind::OFFERED {
                DropdownLink { key: "{kind.slug()}", to: Route::Feed { query: query.with_kind(Some(kind)) },
                    selected: query.kind == Some(kind),
                    label: kind.label(),
                }
            }
        }
    }
}

/// The order of the posts (`PostSort`), as a menu of links like the kinds'.
/// Recommended only signed in: there's nothing to go on otherwise.
#[component]
fn SortFilter(query: FeedQuery) -> Element {
    let signed_in = use_me().is_some();
    let current = query.sort.label();
    rsx! {
        Dropdown {
            id: "discover-sort",
            class: "kind-filter",
            label: format!("Sort posts: {current}"),
            align_end: true,
            trigger: rsx! {
                span { class: "kind-filter-text", "{current}" }
                Icon { paths: icon::CHEVRON_DOWN, size: 16 }
            },
            for sort in PostSort::ALL {
                if sort != PostSort::Recommended || signed_in || query.sort == sort {
                    DropdownLink { key: "{sort.slug()}", to: Route::Feed { query: query.with_sort(sort) },
                        selected: query.sort == sort,
                        label: sort.label(),
                    }
                }
            }
        }
    }
}

/// The posts, a page at a time, in `query`'s order (`fetch_first`). New
/// pages on by the oldest shown, Hot by how many are shown. Recommended's
/// first page is picked from anywhere ("ranked"), so its "Show more"
/// starts again from the newest, skipping what's already shown; so does
/// New's when the first page came back reordered.
///
/// Coming back with Back puts the feed back as you left it (see `memory`);
/// anything else loads it fresh.
#[component]
fn PostList(query: FeedQuery) -> Element {
    let memory = use_feed_memory();
    // Only ever kept in the browser or the app, so server rendering always
    // goes fresh; and in the app, not even asked unless it was Back.
    let kept = use_hook(|| memory.kept(&query).filter(|_| !history::surely_not_back()));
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
        (Restore::To(y), Some(kept)) => rsx! { Posts { initial: kept, scroll_to: y, report: false } },
        // Only the list waits: the bar and heading above are up already.
        _ => rsx! { LoadingBoundary { FreshPosts { query } } },
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Restore {
    Checking,
    /// Back: the kept feed, scrolled to `y`.
    To(f64),
    Fresh,
}

/// Loads the first page, then shows it. One seen before shows at once, from
/// the cache, while it's fetched again.
#[component]
fn FreshPosts(query: FeedQuery) -> Element {
    let memory = use_feed_memory();
    let loaded = use_cached(query.clone(), discover_key, |_| true, fetch_first)?;
    let shown = use_refreshed(&loaded, query.clone(), |_| false, fetch_first);
    // Straight after posting, the new post goes on top.
    let just_posted = use_hook(|| memory.just_posted());
    use_effect(move || memory.shown_just_posted());

    let (mut first, ranked) = match shown.result {
        Some(Ok(page)) => page,
        Some(Err(err)) => return rsx! { LoadError { what: "load posts", err } },
        None => return rsx! { Loading {} },
    };
    if let Some(post) = just_posted.filter(|_| !query.is_filtered()) {
        first.retain(|other| other.id != post.id);
        first.insert(0, post);
    }

    if first.is_empty() {
        // A kind nobody's posted in yet is no page for results. (A search
        // is left out already, by `Feed`.)
        let unlisted = query.kind.is_some() && query.text.trim().is_empty();
        return rsx! {
            if unlisted {
                document::Meta { name: "robots", content: "noindex" }
            }
            div { class: "feed-empty",
                p { "Nobody's posted that yet." }
                if query.is_filtered() {
                    Link { to: Route::discover(), "Clear search and filters" }
                }
            }
        };
    }
    rsx! {
        Posts {
            initial: SavedFeed { query, first, ranked, more: Vec::new(), cursor: None, exhausted: false },
            scroll_to: None,
            report: shown.fresh,
        }
    }
}

/// The first page and what "Show more" has added, kept in `memory` as it
/// grows. `report`: the first page is reported as shown (`ReportShown`):
/// not when it's put back by Back (reported the first time round) or shown
/// from the cache (it's reported once its fresh copy is in).
#[component]
fn Posts(initial: SavedFeed, scroll_to: Option<f64>, report: bool) -> Element {
    let memory = use_feed_memory();
    let SavedFeed { query, first, ranked, .. } = initial.clone();
    // Pages after the first, fetched in the browser by "Show more".
    let mut more = use_signal(|| initial.more.clone());
    // Where the next newest-first page starts: the oldest post of the last
    // one fetched. `None` until "Show more" has fetched one.
    let mut cursor = use_signal(|| initial.cursor);
    let mut exhausted = use_signal(|| initial.exhausted);
    let fetching = use_mutation();

    // Again when the first page is fetched afresh (shown from the cache
    // first), as well as when "Show more" adds to it.
    use_effect(use_reactive((&query, &first, &ranked), move |(query, first, ranked)| {
        memory.keep(SavedFeed { query, first, ranked, more: more(), cursor: cursor(), exhausted: exhausted() });
    }));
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
    // Hot pages on by how far down the order it's got.
    let hot = query.sort == PostSort::Hot && !searching;
    let first_ids: Vec<Uuid> = first.iter().map(|post| post.id).collect();
    let show_more = {
        let query = query.clone();
        move |_| {
            let query = query.clone();
            let mut shown: HashSet<Uuid> = first_ids.iter().copied().collect();
            shown.extend(more.read().iter().map(|post| post.id));
            let call = async move {
                let mut before = cursor().or(first_cursor);
                let mut offset = shown.len();
                // Pages can be all posts already shown at the top (or, Hot,
                // moved down since); keep going until something's new or
                // the feed runs out.
                loop {
                    let page = if hot {
                        fetch_hot(query.kind, offset).await?
                    } else {
                        fetch_page(query.clone(), before).await?
                    };
                    let done = (page.len() as i64) < PAGE_SIZE;
                    if done {
                        exhausted.set(true);
                    }
                    offset += page.len();
                    if let Some(last) = page.last().filter(|_| !hot) {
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
                    return Ok::<_, String>(());
                }
            };
            fetching.run(call, |()| {});
        }
    };

    let first_len = first.len();
    rsx! {
        if report {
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
        if let Some(err) = fetching.error() {
            LoadError { what: "load more", err }
        }
        if has_more {
            button {
                class: "button button-ghost feed-more",
                disabled: fetching.busy(),
                onclick: show_more,
                if fetching.busy() { "Loading…" } else { "Show more" }
            }
        }
    }
}

/// Where a Discover view is kept (`cache::Key::Discover`).
fn discover_key(query: &FeedQuery) -> Key {
    Key::Discover(query.to_string())
}

/// The first page, and whether it's ranked (see `PostList`). A search is
/// best match first whatever the order.
async fn fetch_first(query: FeedQuery) -> Result<(Vec<Post>, bool), String> {
    if query.search().is_some() {
        return fetch_page(query, None).await.map(|posts| (posts, false));
    }
    match query.sort {
        PostSort::New => fetch_page(query, None).await.map(|posts| (posts, false)),
        PostSort::Hot => fetch_hot(query.kind, 0).await.map(|posts| (posts, false)),
        PostSort::Recommended => {
            let page = api::posts::recommended_posts(query.kind).await.map_err(|err| error_text(&err))?;
            Ok((page.posts, page.ranked))
        }
    }
}

async fn fetch_hot(kind: Option<PostKind>, offset: usize) -> Result<Vec<Post>, String> {
    let offset = u32::try_from(offset).unwrap_or(u32::MAX);
    api::posts::hot_posts(kind, offset).await.map_err(|err| error_text(&err))
}

async fn fetch_page(query: FeedQuery, before: Option<DateTime<Utc>>) -> Result<Vec<Post>, String> {
    api::posts::list_posts(query.kind, query.search(), None, before).await.map_err(|err| error_text(&err))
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
