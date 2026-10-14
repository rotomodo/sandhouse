//! The feed's side panel on wide screens: search and the kind filter, pinned
//! to the window's right edge beside the centered feed, and collapsible to a
//! thin rail.

use dioxus::prelude::*;

use super::FeedQuery;
use crate::{
    models::post::PostKind,
    ui::{Route, components::SearchBox},
};

#[component]
pub(super) fn SidePanel(query: FeedQuery, open: Signal<bool>) -> Element {
    let mut open = open;
    let filtered = query.is_filtered();
    let toggle_label = if open() { "Hide search and filters" } else { "Show search and filters" };

    rsx! {
        aside { class: "feed-side", "aria-label": "Search and filters",
            div { class: "feed-side-head",
                if open() {
                    h2 { class: "feed-side-title", "Search & filters" }
                }
                button {
                    class: "side-toggle",
                    r#type: "button",
                    title: toggle_label,
                    "aria-label": toggle_label,
                    "aria-expanded": open(),
                    "aria-controls": "feed-side-body",
                    onclick: move |_| open.toggle(),
                    Chevron {}
                    // Collapsed, a dot says the feed isn't showing everything.
                    if !open() && filtered {
                        span { class: "side-toggle-dot" }
                    }
                }
            }
            div { id: "feed-side-body", class: "feed-side-body", hidden: !open(),
                // Keyed so it shows the new text after navigating, say on
                // "Clear search and filters". In a list of one, since Dioxus
                // ignores the key of a lone component.
                for query in [query.clone()] {
                    SearchBox { key: "{query.text}", query }
                }

                section { class: "side-section",
                    h3 { class: "side-heading", "Kind" }
                    ul { class: "side-list",
                        li {
                            SideLink {
                                to: query.with_kind(None),
                                active: query.kind.is_none(),
                                label: "Everything",
                            }
                        }
                        for kind in PostKind::OFFERED {
                            li { key: "{kind.slug()}",
                                SideLink {
                                    to: query.with_kind(Some(kind)),
                                    active: query.kind == Some(kind),
                                    label: kind.label(),
                                }
                            }
                        }
                    }
                }

                if filtered {
                    Link { class: "side-clear", to: Route::Feed { query: FeedQuery::default() },
                        "Clear search and filters"
                    }
                }
            }
        }
    }
}

#[component]
fn SideLink(to: FeedQuery, active: bool, label: &'static str) -> Element {
    rsx! {
        Link {
            class: if active { "side-item side-item-active" } else { "side-item" },
            // Link marks the current one with aria-current="page" itself.
            to: Route::Feed { query: to },
            "{label}"
        }
    }
}

/// Points right, toward where the panel folds away; CSS flips it when the
/// panel is collapsed.
#[component]
fn Chevron() -> Element {
    rsx! {
        svg {
            class: "side-toggle-icon",
            width: "16",
            height: "16",
            view_box: "0 0 16 16",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.75",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            path { d: "M6 3.5 10.5 8 6 12.5" }
        }
    }
}
