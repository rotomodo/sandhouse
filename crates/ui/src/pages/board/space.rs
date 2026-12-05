//! `/boards/<id>/s/<space>`: a project space, shown as its kind is:
//!
//! - pages: the space's pages as a list (`pages_space.rs`), each opening
//!   in `page.rs`;
//! - todo boards: work items as a list or kanban (`work_items/`);
//! - wikis: its first page, read (`wiki.rs`);
//! - study: its decks and notes (`study/`);
//! - diagrams: its diagrams (`diagram/`), each opening in the editor;
//! - draw: its sketches (`draw/`), each opening in the editor;
//! - slides: its presentations (`slides/`), each opening in the editor;
//! - apps: not available yet (on the `feat/custom-apps` branch);
//! - LaTeX: its documents (`latex/`), each opening in the editor.
//!
//! The space itself comes from the side panel's copy (`BoardCtx::nav`), so
//! there's nothing to fetch before knowing which. Also the old addresses
//! from before spaces (`/items`, `/pages`), and the icon a space shows.

use dioxus::prelude::*;
use uuid::Uuid;

use super::{
    PaneHeader, diagram::DiagramSpace, draw::DrawSpace, latex::LatexSpace, pages_space::PagesSpace,
    slides::SlidesSpace, study::StudySpace, use_board, wiki::WikiHome, work_items::WorkItems,
};
use crate::{
    Route,
    components::{
        EmptyState, Loading, NotHere,
        icon::{self, Icon},
    },
    keyed,
};
use models::space::{Space, SpaceKind};

#[component]
pub fn SpacePage(id: Uuid, space: Uuid, folder: Option<Uuid>, layout: String) -> Element {
    let ctx = use_board();
    let found = ctx.space(space);
    match found {
        // Keyed, so moving to another space starts fresh.
        Some(found) => match found.kind {
            SpaceKind::Pages => keyed(rsx! { PagesSpace { key: "{space}", space: found } }),
            SpaceKind::Todo => keyed(rsx! { WorkItems { key: "{space}", space: found, layout } }),
            SpaceKind::Wiki => keyed(rsx! { WikiHome { key: "{space}", space: found } }),
            SpaceKind::Study => keyed(rsx! { StudySpace { key: "{space}", space: found, folder } }),
            SpaceKind::Diagram => keyed(rsx! { DiagramSpace { key: "{space}", space: found, folder } }),
            SpaceKind::Draw => keyed(rsx! { DrawSpace { key: "{space}", space: found, folder } }),
            SpaceKind::Slides => keyed(rsx! { SlidesSpace { key: "{space}", space: found, folder } }),
            SpaceKind::App => rsx! {
                PaneHeader { span { "{found.title}" } }
                div { class: "bw-scroll",
                    EmptyState { icon: icon::APP, title: "Custom apps aren't available yet" }
                }
            },
            SpaceKind::Latex => keyed(rsx! { LatexSpace { key: "{space}", space: found, folder } }),
        },
        None => rsx! {
            PaneHeader { span { "Not here" } }
            div { class: "bw-scroll",
                NotHere { icon: icon::GRID, noun: "space", back: Route::Trash { id }, back_label: "Look in the trash" }
            }
        },
    }
}

/// `/boards/<id>/items`, from before todo boards: the first one, or the
/// overview if there are none.
#[component]
pub fn LegacyItems(id: Uuid, layout: String) -> Element {
    first_of(id, SpaceKind::Todo, layout)
}

/// `/boards/<id>/pages`, from before pages spaces: the first one, or the
/// overview if there are none.
#[component]
pub fn LegacyPages(id: Uuid) -> Element {
    first_of(id, SpaceKind::Pages, String::new())
}

fn first_of(id: Uuid, kind: SpaceKind, layout: String) -> Element {
    let ctx = use_board();
    let to = match ctx.nav.read().spaces.iter().find(|space| space.kind == kind) {
        Some(space) => Route::SpacePage { id, space: space.id, folder: None, layout },
        None => Route::BoardPage { id },
    };
    rsx! {
        crate::components::Redirect { to,
            div { class: "bw-scroll", Loading {} }
        }
    }
}

/// Where a space opens: a wiki at its home page's own address
/// (`WikiReader`), so the wiki and that page aren't two addresses for one
/// thing; anything else, and a wiki without one, at the space's.
pub(crate) fn space_route(space: &Space) -> Route {
    match space.home_page {
        Some(page) if space.kind.reads_as_wiki() => Route::WikiReader { id: space.board_id, page },
        _ => Route::SpacePage { id: space.board_id, space: space.id, folder: None, layout: String::new() },
    }
}

/// A space's emoji, or its `kind`'s icon if it has none.
#[component]
pub(crate) fn SpaceIcon(kind: SpaceKind, emoji: Option<String>, #[props(default = 16)] size: u32) -> Element {
    rsx! {
        match emoji {
            Some(emoji) => rsx! {
                span { class: "space-emoji", style: "font-size: {size * 7 / 8}px; width: {size}px; height: {size}px;", "aria-hidden": "true", "{emoji}" }
            },
            None => rsx! { Icon { paths: icon::space_kind(kind), size } },
        }
    }
}
