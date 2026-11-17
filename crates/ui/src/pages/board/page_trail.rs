//! Where a page sits, as its header shows it (`PageTrail`): its space, the
//! pages and folders it's in, and it, in the editor (`page.rs`) and in a
//! wiki's reader (`wiki.rs`); and the "Edited … by …" line under its
//! title (`edited_byline`).

use chrono::{DateTime, Utc};
use dioxus::prelude::*;
use uuid::Uuid;

use super::{page::SpaceCrumb, pages_space::when_edited};
use crate::{
    Route,
    components::{
        ago,
        icon::{self, Icon},
    },
};
use models::page::PageSummary;

/// The pages above the one whose parent is `parent`, top first. Bounded, in
/// case of a cycle.
pub(super) fn ancestors(pages: &[PageSummary], parent: Option<Uuid>) -> Vec<&PageSummary> {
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

/// "Edited 3 hours ago by Sam", or just when, if who isn't known.
pub(super) fn edited_byline(at: DateTime<Utc>, by: Option<&str>) -> String {
    let when = when_edited(&ago(at));
    match by {
        Some(by) => format!("Edited {when} by {by}"),
        None => format!("Edited {when}"),
    }
}

/// The breadcrumbs: `space`, then `trail` (the pages and folders above,
/// top first, each leading to `route_for` it), then `here` (the page's
/// title, after its `emoji`). On narrow screens the steps between the
/// space and the last one fold into "…", and on phones only the way back
/// shows; "Parent", under the page, leads up (wiki.css).
#[component]
pub(super) fn PageTrail(
    space: Uuid,
    trail: Vec<PageSummary>,
    here: String,
    emoji: Option<String>,
    route_for: Callback<PageSummary, Route>,
) -> Element {
    let mid = trail.len().saturating_sub(1);
    rsx! {
        span { class: "wk-path",
            SpaceCrumb { space }
            for (i, ancestor) in trail.into_iter().enumerate() {
                span { key: "{ancestor.id}", class: if i < mid { "wk-crumb-step wk-crumb-mid" } else { "wk-crumb-step" },
                    if i == mid && mid > 0 {
                        span { class: "wk-crumb-more", "aria-hidden": "true",
                            span { class: "wk-sep", "›" }
                            "…"
                        }
                    }
                    span { class: "wk-sep", "aria-hidden": "true", "›" }
                    Link { class: "wk-crumb", to: route_for.call(ancestor.clone()),
                        if ancestor.folder {
                            Icon { paths: icon::FOLDER, size: 14 }
                        }
                        if let Some(emoji) = &ancestor.emoji {
                            span { class: "space-emoji", "aria-hidden": "true", "{emoji}" }
                        }
                        span { class: "wk-crumb-label", "{ancestor.display_title()}" }
                    }
                }
            }
            span { class: "wk-sep", "aria-hidden": "true", "›" }
            span { class: "wk-crumb wk-crumb-here", "aria-current": "page",
                if let Some(emoji) = &emoji {
                    span { class: "space-emoji", "aria-hidden": "true", "{emoji}" }
                }
                span { class: "wk-crumb-label", "{here}" }
            }
        }
    }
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
            updated_at: Utc::now(),
            folder: false,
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
}
