//! What's in a public diagram, slides or study space, for anyone with the
//! link, signed in or not (`models::item::PublicItem`): a diagram
//! (`/diagrams/<id>`), a presentation to page through (`/slides/<id>`), a
//! deck's cards to flip (`/decks/<id>`); and the space's own page listing
//! them (`/w/<space>`, from `public_wiki`). Read only, without who made
//! what, as for public wikis. The board publishes the space from its
//! settings (`board/space_dialog.rs`).
//!
//! Each provides a `LinkSource` for its text (slides, cards), so links in
//! it show what anyone may see.

use dioxus::prelude::*;
use uuid::Uuid;

use models::{
    item::{ItemKind, LinkTarget, PublicPlace},
    space::{PublicWiki as Space, SpaceKind},
    study::Card,
};
use crate::{
    Route,
    cache::use_reloaded,
    components::{
        DESCRIPTION_CHARS, EmptyState, Footer, LoadError, Loading, LoadingBoundary, Markdown, Missing, PageIcon, PageMeta, TopBar,
        embed::kind_icon,
        icon::{self, Icon},
        item_links::{use_deck_links, use_slides_links},
        not_found,
    },
    address,
    pages::{DiagramThumb, SlideView},
};

/// What a public space is, as its pages say ("A wiki on <board>").
pub(crate) fn space_phrase(kind: SpaceKind) -> &'static str {
    match kind {
        SpaceKind::Wiki => "A wiki",
        SpaceKind::Diagram => "Diagrams",
        SpaceKind::Slides => "Slides",
        SpaceKind::Study => "Study",
        SpaceKind::Pages | SpaceKind::Todo | SpaceKind::Draw | SpaceKind::App | SpaceKind::Latex => "A space",
    }
}

/// The page around each of these: the top bar, and below it what it's in.
#[component]
fn Frame(children: Element) -> Element {
    rsx! {
        TopBar {}
        main { class: "wr-public pi", {children} }
        Footer {}
    }
}

/// Where a public space is, for its header.
pub(crate) fn place_of(space: &Space) -> PublicPlace {
    PublicPlace {
        board_id: space.space.board_id,
        board_name: space.board_name.clone(),
        space_id: space.space.id,
        space_kind: space.space.kind,
        space_title: space.space.title.clone(),
        space_emoji: space.space.emoji.clone(),
    }
}

/// The header: the thing (or the space), and where it is. Over a wiki's
/// page (`linked`), the space's name links to the wiki, and the page's
/// title below is the heading. `children` go at its end (a PDF button).
#[component]
pub(crate) fn Head(
    place: PublicPlace,
    title: Option<String>,
    kind: Option<ItemKind>,
    #[props(default)] linked: bool,
    children: Element,
) -> Element {
    let space = place.space_id;
    rsx! {
        header { class: "wr-public-head",
            span { class: "wr-public-icon",
                match (kind, place.space_emoji.clone()) {
                    (Some(kind), _) => rsx! { Icon { paths: kind_icon(kind), size: 20 } },
                    (None, Some(emoji)) => rsx! { span { class: "space-emoji", "aria-hidden": "true", "{emoji}" } },
                    (None, None) => rsx! { Icon { paths: icon::space_kind(place.space_kind), size: 20 } },
                }
            }
            div { class: "wr-public-name",
                match title {
                    Some(title) => rsx! { h1 { class: "wr-public-title pi-title", "{title}" } },
                    None if linked => rsx! {
                        Link { class: "wr-public-title", to: Route::PublicWiki { space }, "{place.space_title}" }
                    },
                    None => rsx! { h1 { class: "wr-public-title pi-title", "{place.space_title}" } },
                }
                span { class: "wr-public-board",
                    if kind.is_some() {
                        "In "
                        Link { to: Route::PublicWiki { space }, "{place.space_title}" }
                        ", on "
                    } else {
                        "{space_phrase(place.space_kind)} on "
                    }
                    Link { to: Route::BoardPage { id: place.board_id }, "{place.board_name}" }
                }
            }
            {children}
        }
    }
}

/// Not there, or not public (which look the same).
#[component]
pub(crate) fn Gone(what: &'static str, #[props(default = icon::GLOBE)] icon: &'static [&'static str]) -> Element {
    rsx! {
        Missing { title: "Not found · SandHouse" }
        EmptyState { icon, title: "This {what} isn't here",
            action: rsx! { Link { class: "button button-ghost button-small", to: Route::Home {}, "Go to SandHouse" } },
            "It may not be public any more, or it may have been moved or deleted."
        }
    }
}

/// "Last updated <date>", under a public thing's title.
pub(crate) fn updated(at: chrono::DateTime<chrono::Utc>) -> String {
    // A date, not "3h ago": the same on the server as in the browser.
    format!("Last updated {}", at.format("%B %-d, %Y"))
}

/// `/diagrams/<id>`: a diagram, as big as the page.
#[component]
pub fn PublicDiagramPage(diagram: Uuid) -> Element {
    rsx! { Frame { LoadingBoundary { DiagramLoader { diagram } } } }
}

#[component]
fn DiagramLoader(diagram: Uuid) -> Element {
    let Some(loaded) =
        use_reloaded(use_reactive!(
            |diagram| async move { api::items::public_diagram(diagram).await.map_err(not_found) }
        ))?
    else {
        return rsx! { Loading {} };
    };
    match &*loaded.read() {
        None => rsx! { Loading {} },
        Some(Ok(found)) => {
            let path = address(&Route::PublicDiagramPage { diagram });
            let description = format!("A diagram in {}, on {}.", found.place.space_title, found.place.board_name);
            rsx! {
                PageMeta { title: "{found.title} · {found.place.space_title}", description, path, kind: "article" }
                Head { place: found.place.clone(), title: found.title.clone(), kind: ItemKind::Diagram }
                div { class: "pi-body",
                    div { class: "pi-diagram", DiagramThumb { doc: found.content.clone() } }
                    p { class: "pi-updated", "{updated(found.updated_at)}" }
                }
            }
        }
        Some(Err((true, _))) => rsx! { Gone { what: "diagram" } },
        Some(Err((false, err))) => rsx! { LoadError { what: "open this diagram", err } },
    }
}

/// `/slides/<id>?slide=<n>`: a presentation, a slide at a time, with the
/// arrow keys or the buttons.
#[component]
pub fn PublicSlidesPage(presentation: Uuid, slide: String) -> Element {
    rsx! { Frame { LoadingBoundary { SlidesLoader { presentation, slide } } } }
}

#[component]
fn SlidesLoader(presentation: Uuid, slide: String) -> Element {
    let Some(loaded) = use_reloaded(use_reactive!(|presentation| async move {
        api::items::public_presentation(presentation).await.map_err(not_found)
    }))?
    else {
        return rsx! { Loading {} };
    };
    match &*loaded.read() {
        None => rsx! { Loading {} },
        Some(Ok(found)) => {
            let at = slide.parse::<usize>().unwrap_or(1).max(1);
            rsx! { Slides { key: "{presentation}", found: found.clone(), at } }
        }
        Some(Err((true, _))) => rsx! { Gone { what: "presentation" } },
        Some(Err((false, err))) => rsx! { LoadError { what: "open this presentation", err } },
    }
}

#[component]
fn Slides(found: models::item::PublicPresentation, at: usize) -> Element {
    let id = found.id;
    let doc = found.content.clone();
    let count = doc.slides.len();
    use_slides_links(found.place.board_id, id, true, Some(&doc));
    let at = at.min(count.max(1));
    let go = move |n: usize| {
        navigator().replace(Route::PublicSlidesPage { presentation: id, slide: if n <= 1 { String::new() } else { n.to_string() } });
    };
    let description = format!("A presentation in {}, on {}.", found.place.space_title, found.place.board_name);
    rsx! {
        PageMeta { title: "{found.title} · {found.place.space_title}", description, path: address(&Route::PublicSlidesPage { presentation: id, slide: String::new() }), kind: "article" }
        Head { place: found.place.clone(), title: found.title.clone(), kind: ItemKind::Slides }
        div { class: "pi-body",
            match doc.slides.get(at - 1).cloned() {
                None => rsx! { EmptyState { icon: icon::SLIDES, title: "No slides yet", "This presentation is empty." } },
                Some(slide) => rsx! {
                    div {
                        class: "pi-slides",
                        tabindex: "0",
                        "aria-label": "Slides: use the arrow keys to move between them",
                        onkeydown: move |event: KeyboardEvent| match event.key() {
                            Key::Named(NamedKey::ArrowRight) | Key::Named(NamedKey::PageDown) => if at < count { go(at + 1) },
                            Key::Named(NamedKey::ArrowLeft) | Key::Named(NamedKey::PageUp) => if at > 1 { go(at - 1) },
                            _ => {}
                        },
                        div { class: "pi-slide", SlideView { slide, theme: doc.theme } }
                        nav { class: "pi-pager", "aria-label": "Slides",
                            button { class: "button button-ghost button-small", disabled: at <= 1, onclick: move |_| go(at - 1),
                                Icon { paths: icon::CHEVRON_LEFT, size: 16 }
                                span { "Previous" }
                            }
                            span { class: "pi-count", "{at} of {count}" }
                            button { class: "button button-ghost button-small", disabled: at >= count, onclick: move |_| go(at + 1),
                                span { "Next" }
                                Icon { paths: icon::CHEVRON_RIGHT, size: 16 }
                            }
                        }
                    }
                },
            }
            p { class: "pi-updated", "{updated(found.updated_at)}" }
        }
    }
}

/// `/decks/<id>`: a deck's cards, each turned over by a click.
#[component]
pub fn PublicDeckPage(deck: Uuid) -> Element {
    rsx! { Frame { LoadingBoundary { DeckLoader { deck } } } }
}

#[component]
fn DeckLoader(deck: Uuid) -> Element {
    let Some(loaded) =
        use_reloaded(use_reactive!(|deck| async move { api::items::public_deck(deck).await.map_err(not_found) }))?
    else {
        return rsx! { Loading {} };
    };
    match &*loaded.read() {
        None => rsx! { Loading {} },
        Some(Ok(found)) => rsx! { Deck { key: "{deck}", found: found.clone() } },
        Some(Err((true, _))) => rsx! { Gone { what: "deck" } },
        Some(Err((false, err))) => rsx! { LoadError { what: "open this deck", err } },
    }
}

#[component]
fn Deck(found: models::item::PublicDeck) -> Element {
    let id = found.id;
    let content = found.content.clone();
    use_deck_links(found.place.board_id, id, true, &content.cards);
    let description = match models::wiki::excerpt(&content.description, DESCRIPTION_CHARS) {
        excerpt if excerpt.is_empty() => format!("A deck of flash cards in {}, on {}.", found.place.space_title, found.place.board_name),
        excerpt => excerpt,
    };
    let count = content.cards.len();
    rsx! {
        PageMeta { title: "{found.title} · {found.place.space_title}", description, path: address(&Route::PublicDeckPage { deck: id }), kind: "article" }
        Head { place: found.place.clone(), title: found.title.clone(), kind: ItemKind::Deck }
        div { class: "pi-body",
            if !content.description.trim().is_empty() {
                div { class: "pi-description", Markdown { source: content.description.clone() } }
            }
            p { class: "pi-count",
                if count == 1 { "1 card · " } else { "{count} cards · " }
                span { class: "for-mouse", "click" }
                span { class: "for-touch", "tap" }
                " one to turn it over"
            }
            if content.cards.is_empty() {
                EmptyState { icon: icon::DECK, title: "No cards yet", "This deck is empty." }
            }
            ol { class: "pi-cards",
                for card in content.cards {
                    li { key: "{card.id}", Flip { card } }
                }
            }
            p { class: "pi-updated", "{updated(found.updated_at)}" }
        }
    }
}

/// A card, front up until clicked.
#[component]
fn Flip(card: Card) -> Element {
    let mut turned = use_signal(|| false);
    let (text, drawing, side) =
        if turned() { (card.back.clone(), card.back_diagram.clone(), "Back") } else { (card.front.clone(), card.front_diagram.clone(), "Front") };
    rsx! {
        button {
            class: if turned() { "pi-card pi-card-back" } else { "pi-card" },
            "aria-pressed": "{turned()}",
            onclick: move |_| turned.toggle(),
            span { class: "pi-card-side", "{side}" }
            if !text.is_empty() {
                Markdown { source: text }
            }
            if let Some(doc) = drawing {
                div { class: "pi-card-drawing", DiagramThumb { doc } }
            }
        }
    }
}

/// `/w/<space>` for a diagram, slides or study space: what's in it.
#[component]
pub(crate) fn PublicSpaceIndex(space: Space) -> Element {
    let place = place_of(&space);
    let id = space.space.id;
    let description = format!("{} on {}.", space_phrase(place.space_kind), place.board_name);
    let empty = space.items.is_empty() && space.pages.is_empty();
    rsx! {
        PageMeta { title: "{place.space_title}", description, path: address(&Route::PublicWiki { space: id }), noindex: empty }
        Head { place: place.clone(), title: None::<String>, kind: None::<ItemKind> }
        div { class: "pi-body",
            if empty {
                EmptyState { icon: icon::space_kind(place.space_kind), title: "Nothing here yet", "Come back later." }
            }
            if !space.items.is_empty() {
                ul { class: "pi-list",
                    for item in space.items.iter().cloned() {
                        li { key: "{item.item.id}", Entry { target: item } }
                    }
                }
            }
            if !space.pages.is_empty() {
                h2 { class: "pi-heading", "Notes" }
                ul { class: "pi-list",
                    for page in space.pages.iter().cloned() {
                        li { key: "{page.id}",
                            Link { class: "pi-entry", to: Route::PublicWikiPage { space: id, page: page.id },
                                PageIcon { emoji: page.emoji.clone() }
                                span { "{page.display_title()}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn Entry(target: LinkTarget) -> Element {
    rsx! {
        Link { class: "pi-entry", to: crate::item_route(&target, true),
            Icon { paths: kind_icon(target.item.kind), size: 16 }
            span { "{target.shown_title()}" }
        }
    }
}
