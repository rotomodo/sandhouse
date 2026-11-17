//! `/features` and `/features/<slug>`: what SandHouse does, a page per
//! feature, for people searching for a tool like it (`models::feature`).
//! The text is on the server only (`backend::features`), fetched like any
//! page's data, and the pages are server-rendered, so crawlers that don't
//! run scripts read them whole.
//!
//! Website only, like the blog: the apps stand in for them
//! (`pages::website`).
//!
//! How to add or change one: `docs/guides/feature-pages.md`.

use dioxus::prelude::*;

use models::feature::{Feature, FeatureInfo};

use crate::{
    Route, address,
    cache::use_reloaded,
    components::{
        FEATURES_DESCRIPTION, FeatureData, FeaturesData, Footer, LoadError, Loading, LoadingBoundary, Missing,
        PageMeta, TopBar, markdown::WikiMarkdown,
    },
};

/// Where every page sends people: a board of their own, or Discover.
#[component]
fn Actions() -> Element {
    rsx! {
        div { class: "features-actions",
            Link { class: "button button-primary", to: Route::NewBoard {}, "Start a board, free" }
            Link { class: "button button-ghost", to: Route::discover(), "Browse Discover" }
        }
    }
}

/// `/features`: every feature, each a card linking to its page.
#[component]
pub fn Features() -> Element {
    rsx! {
        PageMeta {
            title: "Features: free collaboration for group projects · SandHouse",
            description: FEATURES_DESCRIPTION,
            path: address(&Route::Features {}),
        }
        TopBar {}
        main { class: "features-index",
            header { class: "features-head",
                p { class: "features-eyebrow", "Everything in SandHouse" }
                h1 { "Find people who share your goal, then build it together" }
                p { class: "features-lead",
                    "A free social site for non-monetary projects: startups, research, indie games, apps, trips and study groups. Meet people on Discover, then plan, write, draw, present and talk on one shared board."
                }
                Actions {}
            }
            LoadingBoundary { FeatureList {} }
        }
        Footer {}
    }
}

/// Every feature, in order.
#[component]
fn FeatureList() -> Element {
    let loaded = use_server_future(api::features::features)?;
    match &*loaded.read() {
        None => rsx! { Loading {} },
        Some(Err(err)) => rsx! { LoadError { what: "load the features", err: err.to_string() } },
        Some(Ok(features)) => rsx! {
            FeaturesData { features: features.clone() }
            ul { class: "features-grid",
                for feature in features.iter() {
                    li { key: "{feature.slug}", FeatureCard { feature: feature.clone() } }
                }
            }
        },
    }
}

/// A feature in the index: its name and what it does.
#[component]
fn FeatureCard(feature: FeatureInfo) -> Element {
    rsx! {
        Link { class: "features-card", to: Route::FeaturePage { slug: feature.slug.clone() },
            h2 { class: "features-card-name", "{feature.name}" }
            p { class: "features-card-text", "{feature.description}" }
        }
    }
}

/// `/features/<slug>`: one feature.
#[component]
pub fn FeaturePage(slug: String) -> Element {
    rsx! {
        TopBar {}
        main { class: "feature-page", LoadingBoundary { Article { slug } } }
        Footer {}
    }
}

/// The feature itself, once it's loaded.
#[component]
fn Article(slug: String) -> Element {
    let Some(loaded) = use_reloaded(use_reactive!(|slug| api::features::feature(slug)))? else {
        return rsx! { Loading {} };
    };
    match &*loaded.read() {
        None => rsx! { Loading {} },
        Some(Err(err)) => rsx! { LoadError { what: "open this page", err: err.to_string() } },
        Some(Ok(None)) => rsx! {
            Missing { title: "Not found · SandHouse" }
            div { class: "feature-missing",
                h1 { "No such page" }
                p { "It may have moved. "
                    Link { to: Route::Features {}, "See every feature" }
                    "."
                }
            }
        },
        Some(Ok(Some(feature))) => rsx! { FeatureView { feature: feature.clone() } },
    }
}

#[component]
fn FeatureView(feature: Feature) -> Element {
    let info = &feature.info;
    rsx! {
        PageMeta {
            title: "{info.title} · SandHouse",
            description: info.description.clone(),
            path: address(&Route::FeaturePage { slug: info.slug.clone() }),
        }
        FeatureData { feature: feature.clone() }
        article { class: "feature",
            header { class: "feature-head",
                p { class: "features-eyebrow",
                    Link { to: Route::Features {}, "Features" }
                    " · {info.name}"
                }
                h1 { class: "feature-title", "{feature.heading}" }
                p { class: "features-lead", "{feature.lead}" }
                Actions {}
            }
            // As a wiki page reads: ids on headings, so a section can be
            // linked to (and cited) on its own.
            div { class: "feature-body", WikiMarkdown { source: feature.body.clone(), links: Vec::new() } }
            if !feature.questions.is_empty() {
                section { class: "feature-questions", "aria-labelledby": "questions",
                    h2 { id: "questions", "Questions people ask" }
                    for question in feature.questions.iter() {
                        h3 { key: "{question.question}", "{question.question}" }
                        p { "{question.answer}" }
                    }
                }
            }
        }
        aside { class: "feature-cta", "aria-label": "Start on SandHouse",
            p { class: "feature-cta-title", "Go from idea to reality in one place" }
            p { class: "feature-cta-text",
                "Start a board in seconds with no account required, or explore Discover to find people working on projects like yours. Free to use."
            }
            Actions {}
        }
        nav { class: "feature-pager", "aria-label": "More features",
            if let Some(previous) = &feature.previous {
                Link { class: "feature-pager-link", to: Route::FeaturePage { slug: previous.slug.clone() },
                    span { class: "feature-pager-dir", "Previous" }
                    span { class: "feature-pager-name", "{previous.name}" }
                }
            }
            Link { class: "feature-pager-link feature-pager-all", to: Route::Features {},
                span { class: "feature-pager-dir", "All features" }
            }
            if let Some(next) = &feature.next {
                Link { class: "feature-pager-link feature-pager-next", to: Route::FeaturePage { slug: next.slug.clone() },
                    span { class: "feature-pager-dir", "Next" }
                    span { class: "feature-pager-name", "{next.name}" }
                }
            }
        }
    }
}
